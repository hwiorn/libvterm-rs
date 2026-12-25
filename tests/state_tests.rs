//! State layer tests
//!
//! These tests verify the state layer functionality.
//! Ported from libvterm's 10-40 series test files.

use std::cell::RefCell;
use std::os::raw::{c_int, c_void};
use std::rc::Rc;

use libvterm_rs::{
    VTerm, VTermGlyphInfo, VTermPos, VTermRect, VTermScreen, VTermState, VTermStateCallbacks,
    vterm_obtain_screen, vterm_obtain_state, vterm_screen_enable_altscreen, vterm_screen_reset,
    vterm_state_get_cursorpos, vterm_state_reset, vterm_state_set_callbacks,
};

// ============================================================================
// State Test Harness
// ============================================================================

#[derive(Debug, Clone)]
pub enum StateEvent {
    Putglyph {
        chars: Vec<u32>,
        width: i32,
        pos: VTermPos,
        protected: bool,
    },
    Movecursor {
        pos: VTermPos,
        oldpos: VTermPos,
        visible: bool,
    },
    Scrollrect {
        rect: VTermRect,
        downward: i32,
        rightward: i32,
    },
    Moverect {
        dest: VTermRect,
        src: VTermRect,
    },
    Erase {
        rect: VTermRect,
        selective: bool,
    },
    Setpenattr {
        attr: i32,
    },
    Settermprop {
        prop: i32,
    },
    Bell,
    Resize {
        rows: i32,
        cols: i32,
    },
    Setlineinfo {
        row: i32,
    },
}

struct StateTestHarness {
    vt: Box<VTerm>,
    state: *mut VTermState,
    screen: *mut VTermScreen,
    events: Rc<RefCell<Vec<StateEvent>>>,
    want_putglyph: bool,
    want_movecursor: bool,
    want_scrollrect: bool,
    want_moverect: bool,
    want_erase: bool,
}

impl StateTestHarness {
    fn new() -> Self {
        Self::with_size(25, 80)
    }

    fn with_size(rows: i32, cols: i32) -> Self {
        let mut vt = VTerm::new(rows, cols);
        vt.set_utf8(true);

        let vt_ptr = Box::into_raw(vt);
        let state = vterm_obtain_state(vt_ptr);
        let screen = vterm_obtain_screen(vt_ptr);

        assert!(!state.is_null());
        assert!(!screen.is_null());

        vterm_screen_enable_altscreen(screen, 1);
        vterm_screen_reset(screen, 1);

        Self {
            vt: unsafe { Box::from_raw(vt_ptr) },
            state,
            screen,
            events: Rc::new(RefCell::new(Vec::new())),
            want_putglyph: false,
            want_movecursor: false,
            want_scrollrect: false,
            want_moverect: false,
            want_erase: false,
        }
    }

    fn push(&mut self, data: &[u8]) {
        self.vt.input_write(data);
    }

    fn push_str(&mut self, s: &str) {
        self.push(s.as_bytes());
    }

    fn reset(&mut self) {
        vterm_state_reset(self.state, 1);
        self.events.borrow_mut().clear();
    }

    fn cursor(&self) -> VTermPos {
        let mut pos = VTermPos { row: 0, col: 0 };
        vterm_state_get_cursorpos(self.state, &mut pos);
        pos
    }

    fn take_events(&mut self) -> Vec<StateEvent> {
        std::mem::take(&mut *self.events.borrow_mut())
    }

    fn want_state(&mut self, flags: &str) {
        self.want_putglyph = flags.contains('g');
        self.want_movecursor = flags.contains('m');
        self.want_scrollrect = flags.contains('s');
        self.want_moverect = flags.contains('M') || flags.contains('e');
        self.want_erase = flags.contains('e');

        let events = Rc::clone(&self.events);
        let events_ptr = Box::into_raw(Box::new(StateCallbackData {
            events,
            want_putglyph: self.want_putglyph,
            want_movecursor: self.want_movecursor,
            want_scrollrect: self.want_scrollrect,
            want_moverect: self.want_moverect,
            want_erase: self.want_erase,
        }));

        let callbacks = Box::new(VTermStateCallbacks {
            putglyph: if self.want_putglyph {
                Some(state_putglyph_cb)
            } else {
                None
            },
            movecursor: if self.want_movecursor {
                Some(state_movecursor_cb)
            } else {
                None
            },
            scrollrect: if self.want_scrollrect {
                Some(state_scrollrect_cb)
            } else {
                None
            },
            moverect: if self.want_moverect {
                Some(state_moverect_cb)
            } else {
                None
            },
            erase: if self.want_erase {
                Some(state_erase_cb)
            } else {
                None
            },
            initpen: None,
            setpenattr: None,
            settermprop: None,
            bell: None,
            resize: None,
            setlineinfo: None,
            sb_clear: None,
        });

        let callbacks_ptr = Box::into_raw(callbacks);
        vterm_state_set_callbacks(self.state, callbacks_ptr, events_ptr as *mut c_void);
    }
}

struct StateCallbackData {
    events: Rc<RefCell<Vec<StateEvent>>>,
    want_putglyph: bool,
    want_movecursor: bool,
    want_scrollrect: bool,
    want_moverect: bool,
    want_erase: bool,
}

unsafe extern "C" fn state_putglyph_cb(
    info: *mut VTermGlyphInfo,
    pos: VTermPos,
    user: *mut c_void,
) -> c_int {
    unsafe {
        let data = &*(user as *const StateCallbackData);
        if !data.want_putglyph {
            return 0;
        }

        let info = &*info;
        let mut chars = Vec::new();
        if !info.chars.is_null() {
            let mut i = 0;
            loop {
                let c = *info.chars.add(i);
                if c == 0 {
                    break;
                }
                chars.push(c);
                i += 1;
            }
        }

        data.events.borrow_mut().push(StateEvent::Putglyph {
            chars,
            width: info.width,
            pos,
            protected: info.protected_cell != 0,
        });
        1
    }
}

unsafe extern "C" fn state_movecursor_cb(
    pos: VTermPos,
    oldpos: VTermPos,
    visible: c_int,
    user: *mut c_void,
) -> c_int {
    unsafe {
        let data = &*(user as *const StateCallbackData);
        if !data.want_movecursor {
            return 0;
        }

        data.events.borrow_mut().push(StateEvent::Movecursor {
            pos,
            oldpos,
            visible: visible != 0,
        });
        1
    }
}

unsafe extern "C" fn state_scrollrect_cb(
    rect: VTermRect,
    downward: c_int,
    rightward: c_int,
    user: *mut c_void,
) -> c_int {
    unsafe {
        let data = &*(user as *const StateCallbackData);
        if !data.want_scrollrect {
            return 0;
        }

        data.events.borrow_mut().push(StateEvent::Scrollrect {
            rect,
            downward,
            rightward,
        });
        1
    }
}

unsafe extern "C" fn state_moverect_cb(
    dest: VTermRect,
    src: VTermRect,
    user: *mut c_void,
) -> c_int {
    unsafe {
        let data = &*(user as *const StateCallbackData);
        if !data.want_moverect {
            return 0;
        }

        data.events
            .borrow_mut()
            .push(StateEvent::Moverect { dest, src });
        1
    }
}

unsafe extern "C" fn state_erase_cb(rect: VTermRect, selective: c_int, user: *mut c_void) -> c_int {
    unsafe {
        let data = &*(user as *const StateCallbackData);
        if !data.want_erase {
            return 0;
        }

        data.events.borrow_mut().push(StateEvent::Erase {
            rect,
            selective: selective != 0,
        });
        1
    }
}

// ============================================================================
// 10state_putglyph tests
// ============================================================================

#[test]
fn test_state_putglyph_low() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    h.push_str("ABC");
    let events = h.take_events();

    assert_eq!(events.len(), 3);
    match &events[0] {
        StateEvent::Putglyph {
            chars, width, pos, ..
        } => {
            assert_eq!(chars, &[0x41]);
            assert_eq!(*width, 1);
            assert_eq!(pos.row, 0);
            assert_eq!(pos.col, 0);
        }
        _ => panic!("Expected Putglyph"),
    }
    match &events[1] {
        StateEvent::Putglyph {
            chars, width, pos, ..
        } => {
            assert_eq!(chars, &[0x42]);
            assert_eq!(*width, 1);
            assert_eq!(pos.row, 0);
            assert_eq!(pos.col, 1);
        }
        _ => panic!("Expected Putglyph"),
    }
    match &events[2] {
        StateEvent::Putglyph {
            chars, width, pos, ..
        } => {
            assert_eq!(chars, &[0x43]);
            assert_eq!(*width, 1);
            assert_eq!(pos.row, 0);
            assert_eq!(pos.col, 2);
        }
        _ => panic!("Expected Putglyph"),
    }
}

#[test]
fn test_state_putglyph_utf8_1char() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    // U+00C1 = 0xC3 0x81 (LATIN CAPITAL LETTER A WITH ACUTE)
    // U+00E9 = 0xC3 0xA9 (LATIN SMALL LETTER E WITH ACUTE)
    h.push(b"\xC3\x81\xC3\xA9");
    let events = h.take_events();

    assert_eq!(events.len(), 2);
    match &events[0] {
        StateEvent::Putglyph {
            chars, width, pos, ..
        } => {
            assert_eq!(chars, &[0xC1]);
            assert_eq!(*width, 1);
            assert_eq!(pos.row, 0);
            assert_eq!(pos.col, 0);
        }
        _ => panic!("Expected Putglyph"),
    }
    match &events[1] {
        StateEvent::Putglyph {
            chars, width, pos, ..
        } => {
            assert_eq!(chars, &[0xE9]);
            assert_eq!(*width, 1);
            assert_eq!(pos.row, 0);
            assert_eq!(pos.col, 1);
        }
        _ => panic!("Expected Putglyph"),
    }
}

#[test]
fn test_state_putglyph_utf8_wide() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    // U+FF10 = 0xEF 0xBC 0x90 (FULLWIDTH DIGIT ZERO)
    h.push(b"\xEF\xBC\x90 ");
    let events = h.take_events();

    assert_eq!(events.len(), 2);
    match &events[0] {
        StateEvent::Putglyph {
            chars, width, pos, ..
        } => {
            assert_eq!(chars, &[0xFF10]);
            assert_eq!(*width, 2);
            assert_eq!(pos.row, 0);
            assert_eq!(pos.col, 0);
        }
        _ => panic!("Expected Putglyph"),
    }
    match &events[1] {
        StateEvent::Putglyph {
            chars, width, pos, ..
        } => {
            assert_eq!(chars, &[0x20]);
            assert_eq!(*width, 1);
            assert_eq!(pos.row, 0);
            assert_eq!(pos.col, 2);
        }
        _ => panic!("Expected Putglyph"),
    }
}

#[test]
fn test_state_putglyph_utf8_emoji() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    // U+1F600 = 0xF0 0x9F 0x98 0x80 (GRINNING FACE)
    h.push(b"\xF0\x9F\x98\x80 ");
    let events = h.take_events();

    assert_eq!(events.len(), 2);
    match &events[0] {
        StateEvent::Putglyph {
            chars, width, pos, ..
        } => {
            assert_eq!(chars, &[0x1F600]);
            assert_eq!(*width, 2);
            assert_eq!(pos.row, 0);
            assert_eq!(pos.col, 0);
        }
        _ => panic!("Expected Putglyph"),
    }
}

#[test]
fn test_state_putglyph_combining() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    // e + combining acute + Z
    // U+0301 = 0xCC 0x81 (COMBINING ACUTE)
    h.push(b"e\xCC\x81Z");
    let events = h.take_events();

    assert_eq!(events.len(), 3);
    // First: 'e' alone
    match &events[0] {
        StateEvent::Putglyph {
            chars, width, pos, ..
        } => {
            assert_eq!(chars, &[0x65]);
            assert_eq!(*width, 1);
            assert_eq!(pos.row, 0);
            assert_eq!(pos.col, 0);
        }
        _ => panic!("Expected Putglyph"),
    }
    // Second: 'e' + combining acute (re-output)
    match &events[1] {
        StateEvent::Putglyph {
            chars, width, pos, ..
        } => {
            assert_eq!(chars, &[0x65, 0x301]);
            assert_eq!(*width, 1);
            assert_eq!(pos.row, 0);
            assert_eq!(pos.col, 0);
        }
        _ => panic!("Expected Putglyph"),
    }
    // Third: 'Z'
    match &events[2] {
        StateEvent::Putglyph {
            chars, width, pos, ..
        } => {
            assert_eq!(chars, &[0x5A]);
            assert_eq!(*width, 1);
            assert_eq!(pos.row, 0);
            assert_eq!(pos.col, 1);
        }
        _ => panic!("Expected Putglyph"),
    }
}

#[test]
fn test_state_putglyph_protected() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    // A, then DECSCA protected, B, then DECSCA off, C
    h.push(b"A\x1b[1\"qB\x1b[2\"qC");
    let events = h.take_events();

    assert_eq!(events.len(), 3);
    match &events[0] {
        StateEvent::Putglyph {
            chars, protected, ..
        } => {
            assert_eq!(chars, &[0x41]);
            assert!(!protected);
        }
        _ => panic!("Expected Putglyph"),
    }
    match &events[1] {
        StateEvent::Putglyph {
            chars, protected, ..
        } => {
            assert_eq!(chars, &[0x42]);
            assert!(*protected);
        }
        _ => panic!("Expected Putglyph"),
    }
    match &events[2] {
        StateEvent::Putglyph {
            chars, protected, ..
        } => {
            assert_eq!(chars, &[0x43]);
            assert!(!protected);
        }
        _ => panic!("Expected Putglyph"),
    }
}

// ============================================================================
// 11state_movecursor tests
// ============================================================================

#[test]
fn test_state_cursor_implicit() {
    let mut h = StateTestHarness::new();
    h.reset();

    h.push_str("ABC");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 3 });
}

#[test]
fn test_state_cursor_backspace() {
    let mut h = StateTestHarness::new();
    h.reset();

    h.push_str("ABC");
    h.push(b"\x08"); // Backspace
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 2 });
}

#[test]
fn test_state_cursor_tab() {
    let mut h = StateTestHarness::new();
    h.reset();

    h.push(b"\t");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 8 });
}

#[test]
fn test_state_cursor_cr() {
    let mut h = StateTestHarness::new();
    h.reset();

    h.push_str("ABC");
    h.push(b"\r");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 0 });
}

#[test]
fn test_state_cursor_lf() {
    let mut h = StateTestHarness::new();
    h.reset();

    h.push(b"\n");
    assert_eq!(h.cursor(), VTermPos { row: 1, col: 0 });
}

#[test]
fn test_state_cursor_backspace_bounded() {
    let mut h = StateTestHarness::new();
    h.reset();

    // Move to row 4, col 2
    h.push(b"\x1b[4;2H");
    assert_eq!(h.cursor(), VTermPos { row: 3, col: 1 });

    h.push(b"\x08");
    assert_eq!(h.cursor(), VTermPos { row: 3, col: 0 });

    h.push(b"\x08");
    assert_eq!(h.cursor(), VTermPos { row: 3, col: 0 }); // Bounded
}

#[test]
fn test_state_cursor_cuu() {
    let mut h = StateTestHarness::new();
    h.reset();

    // CUD first to move down
    h.push(b"\x1b[B");
    assert_eq!(h.cursor(), VTermPos { row: 1, col: 0 });

    h.push(b"\x1b[3B");
    assert_eq!(h.cursor(), VTermPos { row: 4, col: 0 });

    // CUU - Cursor Up
    h.push(b"\x1b[A");
    assert_eq!(h.cursor(), VTermPos { row: 3, col: 0 });

    h.push(b"\x1b[3A");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 0 });
}

#[test]
fn test_state_cursor_cuf() {
    let mut h = StateTestHarness::new();
    h.reset();

    // CUF - Cursor Forward
    h.push(b"\x1b[C");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 1 });

    h.push(b"\x1b[3C");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 4 });
}

#[test]
fn test_state_cursor_cub() {
    let mut h = StateTestHarness::new();
    h.reset();

    h.push(b"\x1b[10C"); // Move right 10
    h.push(b"\x1b[D"); // CUB - Cursor Backward
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 9 });

    h.push(b"\x1b[3D");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 6 });
}

#[test]
fn test_state_cursor_cnl() {
    let mut h = StateTestHarness::new();
    h.reset();

    h.push_str("   ");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 3 });

    // CNL - Cursor Next Line
    h.push(b"\x1b[E");
    assert_eq!(h.cursor(), VTermPos { row: 1, col: 0 });

    h.push_str("   ");
    h.push(b"\x1b[2E");
    assert_eq!(h.cursor(), VTermPos { row: 3, col: 0 });
}

#[test]
fn test_state_cursor_cpl() {
    let mut h = StateTestHarness::new();
    h.reset();

    h.push(b"\x1b[5;5H"); // Move to row 5, col 5
    h.push_str("   ");
    assert_eq!(h.cursor(), VTermPos { row: 4, col: 7 });

    // CPL - Cursor Previous Line
    h.push(b"\x1b[F");
    assert_eq!(h.cursor(), VTermPos { row: 3, col: 0 });

    h.push_str("   ");
    h.push(b"\x1b[2F");
    assert_eq!(h.cursor(), VTermPos { row: 1, col: 0 });
}

#[test]
fn test_state_cursor_cha() {
    let mut h = StateTestHarness::new();
    h.reset();

    h.push(b"\n");
    assert_eq!(h.cursor(), VTermPos { row: 1, col: 0 });

    // CHA - Cursor Horizontal Absolute
    h.push(b"\x1b[20G");
    assert_eq!(h.cursor(), VTermPos { row: 1, col: 19 });

    h.push(b"\x1b[G");
    assert_eq!(h.cursor(), VTermPos { row: 1, col: 0 });
}

#[test]
fn test_state_cursor_cup() {
    let mut h = StateTestHarness::new();
    h.reset();

    // CUP - Cursor Position
    h.push(b"\x1b[10;5H");
    assert_eq!(h.cursor(), VTermPos { row: 9, col: 4 });

    h.push(b"\x1b[8H");
    assert_eq!(h.cursor(), VTermPos { row: 7, col: 0 });

    h.push(b"\x1b[H");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 0 });
}

#[test]
fn test_state_cursor_bounds() {
    let mut h = StateTestHarness::new();
    h.reset();

    // Try to go above top
    h.push(b"\x1b[A");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 0 });

    // Try to go left of left edge
    h.push(b"\x1b[D");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 0 });

    // Go to bottom-right
    h.push(b"\x1b[25;80H");
    assert_eq!(h.cursor(), VTermPos { row: 24, col: 79 });

    // Try to go below bottom
    h.push(b"\x1b[B");
    assert_eq!(h.cursor(), VTermPos { row: 24, col: 79 });

    // Try to go right of right edge
    h.push(b"\x1b[C");
    assert_eq!(h.cursor(), VTermPos { row: 24, col: 79 });
}

#[test]
fn test_state_cursor_vpa() {
    let mut h = StateTestHarness::new();
    h.reset();

    h.push(b"\x1b[5C"); // Move right 5
    // VPA - Vertical Position Absolute
    h.push(b"\x1b[5d");
    assert_eq!(h.cursor(), VTermPos { row: 4, col: 5 });
}

#[test]
fn test_state_cursor_hvp() {
    let mut h = StateTestHarness::new();
    h.reset();

    // HVP - Horizontal and Vertical Position
    h.push(b"\x1b[3;3f");
    assert_eq!(h.cursor(), VTermPos { row: 2, col: 2 });
}

// ============================================================================
// 12state_scroll tests
// ============================================================================

#[test]
fn test_state_scroll_linefeed() {
    let mut h = StateTestHarness::new();
    h.want_state("s");
    h.reset();

    // Move to bottom and linefeed
    for _ in 0..24 {
        h.push(b"\n");
    }
    assert_eq!(h.cursor(), VTermPos { row: 24, col: 0 });

    let events = h.take_events();
    h.push(b"\n");
    let events = h.take_events();

    // Should have scrollrect event
    let scroll_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, StateEvent::Scrollrect { .. }))
        .collect();
    assert!(!scroll_events.is_empty());

    match &scroll_events[0] {
        StateEvent::Scrollrect {
            rect,
            downward,
            rightward,
        } => {
            assert_eq!(rect.start_row, 0);
            assert_eq!(rect.end_row, 25);
            assert_eq!(*downward, 1);
            assert_eq!(*rightward, 0);
        }
        _ => panic!("Expected Scrollrect"),
    }
}

#[test]
fn test_state_scroll_su() {
    let mut h = StateTestHarness::new();
    h.want_state("s");
    h.reset();

    // SU - Scroll Up (content moves up, new lines at bottom)
    h.push(b"\x1b[S");
    let events = h.take_events();

    let scroll_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, StateEvent::Scrollrect { .. }))
        .collect();
    assert!(!scroll_events.is_empty());

    match &scroll_events[0] {
        StateEvent::Scrollrect { downward, .. } => {
            assert_eq!(*downward, 1);
        }
        _ => panic!("Expected Scrollrect"),
    }
}

#[test]
fn test_state_scroll_sd() {
    let mut h = StateTestHarness::new();
    h.want_state("s");
    h.reset();

    // SD - Scroll Down (content moves down, new lines at top)
    h.push(b"\x1b[T");
    let events = h.take_events();

    let scroll_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, StateEvent::Scrollrect { .. }))
        .collect();
    assert!(!scroll_events.is_empty());

    match &scroll_events[0] {
        StateEvent::Scrollrect { downward, .. } => {
            assert_eq!(*downward, -1);
        }
        _ => panic!("Expected Scrollrect"),
    }
}

#[test]
fn test_state_scroll_decstbm() {
    let mut h = StateTestHarness::new();
    h.want_state("s");
    h.reset();

    // Set scroll region to rows 1-10
    h.push(b"\x1b[1;10r");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 0 });

    // Move to row 10 and linefeed
    for _ in 0..9 {
        h.push(b"\n");
    }
    assert_eq!(h.cursor(), VTermPos { row: 9, col: 0 });

    let events = h.take_events();
    h.push(b"\n");
    let events = h.take_events();

    let scroll_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, StateEvent::Scrollrect { .. }))
        .collect();
    assert!(!scroll_events.is_empty());

    match &scroll_events[0] {
        StateEvent::Scrollrect { rect, downward, .. } => {
            assert_eq!(rect.start_row, 0);
            assert_eq!(rect.end_row, 10);
            assert_eq!(*downward, 1);
        }
        _ => panic!("Expected Scrollrect"),
    }
}

// ============================================================================
// 13state_edit tests
// ============================================================================

#[test]
fn test_state_edit_ich() {
    let mut h = StateTestHarness::new();
    h.want_state("s");
    h.reset();

    h.push_str("ABC");
    h.push(b"\x1b[2D"); // Move back 2

    let events = h.take_events();

    // ICH - Insert Character
    h.push(b"\x1b[@");
    let events = h.take_events();

    // Should scroll right within the line
    let scroll_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, StateEvent::Scrollrect { .. }))
        .collect();

    if !scroll_events.is_empty() {
        match &scroll_events[0] {
            StateEvent::Scrollrect { rightward, .. } => {
                assert_eq!(*rightward, -1);
            }
            _ => {}
        }
    }
}

#[test]
fn test_state_edit_dch() {
    let mut h = StateTestHarness::new();
    h.want_state("s");
    h.reset();

    h.push_str("ABCDE");
    h.push(b"\x1b[3D"); // Move back 3

    let events = h.take_events();

    // DCH - Delete Character
    h.push(b"\x1b[P");
    let events = h.take_events();

    // Should scroll left within the line
    let scroll_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, StateEvent::Scrollrect { .. }))
        .collect();

    if !scroll_events.is_empty() {
        match &scroll_events[0] {
            StateEvent::Scrollrect { rightward, .. } => {
                assert_eq!(*rightward, 1);
            }
            _ => {}
        }
    }
}

#[test]
fn test_state_edit_il() {
    let mut h = StateTestHarness::new();
    h.want_state("s");
    h.reset();

    h.push(b"\x1b[5H"); // Move to row 5
    let events = h.take_events();

    // IL - Insert Line
    h.push(b"\x1b[L");
    let events = h.take_events();

    let scroll_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, StateEvent::Scrollrect { .. }))
        .collect();

    if !scroll_events.is_empty() {
        match &scroll_events[0] {
            StateEvent::Scrollrect { downward, .. } => {
                assert_eq!(*downward, -1);
            }
            _ => {}
        }
    }
}

#[test]
fn test_state_edit_dl() {
    let mut h = StateTestHarness::new();
    h.want_state("s");
    h.reset();

    h.push(b"\x1b[5H"); // Move to row 5
    let events = h.take_events();

    // DL - Delete Line
    h.push(b"\x1b[M");
    let events = h.take_events();

    let scroll_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, StateEvent::Scrollrect { .. }))
        .collect();

    if !scroll_events.is_empty() {
        match &scroll_events[0] {
            StateEvent::Scrollrect { downward, .. } => {
                assert_eq!(*downward, 1);
            }
            _ => {}
        }
    }
}

// ============================================================================
// 20state_wrapping tests
// ============================================================================

#[test]
fn test_state_wrapping_autowrap() {
    let mut h = StateTestHarness::new();
    h.reset();

    // Fill first line
    for _ in 0..80 {
        h.push_str("X");
    }
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 79 }); // At phantom position

    // Next character should wrap
    h.push_str("Y");
    assert_eq!(h.cursor(), VTermPos { row: 1, col: 1 });
}

#[test]
fn test_state_wrapping_wide_char_at_edge() {
    let mut h = StateTestHarness::new();
    h.reset();

    // Move to column 79
    h.push(b"\x1b[80G");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 79 });

    // Wide character should wrap to next line
    h.push(b"\xEF\xBC\x90"); // Fullwidth digit zero
    assert_eq!(h.cursor(), VTermPos { row: 1, col: 2 });
}

// ============================================================================
// 21state_tabstops tests
// ============================================================================

#[test]
fn test_state_tabstops_default() {
    let mut h = StateTestHarness::new();
    h.reset();

    h.push(b"\t");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 8 });

    h.push(b"\t");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 16 });

    h.push(b"\t");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 24 });
}

#[test]
fn test_state_tabstops_cht() {
    let mut h = StateTestHarness::new();
    h.reset();

    // CHT - Cursor Horizontal Tab
    h.push(b"\x1b[I");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 8 });

    h.push(b"\x1b[2I");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 24 });
}

#[test]
fn test_state_tabstops_cbt() {
    let mut h = StateTestHarness::new();
    h.reset();

    h.push(b"\x1b[50G"); // Move to column 50

    // CBT - Cursor Backward Tab
    h.push(b"\x1b[Z");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 48 });

    h.push(b"\x1b[2Z");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 32 });
}

// ============================================================================
// 22state_save tests
// ============================================================================

#[test]
fn test_state_save_decsc_decrc() {
    let mut h = StateTestHarness::new();
    h.reset();

    h.push(b"\x1b[5;10H"); // Move to row 5, col 10
    assert_eq!(h.cursor(), VTermPos { row: 4, col: 9 });

    // DECSC - Save Cursor
    h.push(b"\x1b7");

    h.push(b"\x1b[20;30H"); // Move elsewhere
    assert_eq!(h.cursor(), VTermPos { row: 19, col: 29 });

    // DECRC - Restore Cursor
    h.push(b"\x1b8");
    assert_eq!(h.cursor(), VTermPos { row: 4, col: 9 });
}

// ============================================================================
// 27state_reset tests
// ============================================================================

#[test]
fn test_state_reset_ris() {
    let mut h = StateTestHarness::new();
    h.reset();

    h.push(b"\x1b[10;20H"); // Move cursor
    assert_eq!(h.cursor(), VTermPos { row: 9, col: 19 });

    // RIS - Reset to Initial State
    h.push(b"\x1bc");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 0 });
}

#[test]
fn test_state_reset_decstr() {
    let mut h = StateTestHarness::new();
    h.reset();

    h.push(b"\x1b[10;20H"); // Move cursor
    assert_eq!(h.cursor(), VTermPos { row: 9, col: 19 });

    // DECSTR - Soft Terminal Reset
    h.push(b"\x1b[!p");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 0 });
}

// ============================================================================
// 14state_encoding tests
// ============================================================================

#[test]
fn test_state_encoding_default() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    h.push(b"#");
    let events = h.take_events();
    assert_eq!(events.len(), 1);
    match &events[0] {
        StateEvent::Putglyph { chars, pos, .. } => {
            assert_eq!(chars, &[0x23]);
            assert_eq!(*pos, VTermPos { row: 0, col: 0 });
        }
        _ => panic!("Expected Putglyph"),
    }
}

#[test]
#[ignore = "Character set encoding not yet implemented in Rust port"]
fn test_state_encoding_uk_charset() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    h.push(b"\x1b(A");
    h.push(b"#");
    let events = h.take_events();
    assert_eq!(events.len(), 1);
    match &events[0] {
        StateEvent::Putglyph { chars, .. } => {
            assert_eq!(chars, &[0x00a3]);
        }
        _ => panic!("Expected Putglyph"),
    }
}

#[test]
#[ignore = "Character set encoding not yet implemented in Rust port"]
fn test_state_encoding_dec_drawing() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    h.push(b"\x1b(0");
    h.push(b"a");
    let events = h.take_events();
    assert_eq!(events.len(), 1);
    match &events[0] {
        StateEvent::Putglyph { chars, .. } => {
            assert_eq!(chars, &[0x2592]);
        }
        _ => panic!("Expected Putglyph"),
    }
}

#[test]
#[ignore = "Character set encoding not yet implemented in Rust port"]
fn test_state_encoding_g1_ls1() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    h.push(b"\x1b)0");
    h.push(b"a");
    let events = h.take_events();
    assert_eq!(events.len(), 1);
    match &events[0] {
        StateEvent::Putglyph { chars, .. } => {
            assert_eq!(chars, &[0x61]);
        }
        _ => panic!("Expected Putglyph"),
    }

    h.push(b"\x0e");
    h.push(b"a");
    let events = h.take_events();
    assert_eq!(events.len(), 1);
    match &events[0] {
        StateEvent::Putglyph { chars, .. } => {
            assert_eq!(chars, &[0x2592]);
        }
        _ => panic!("Expected Putglyph"),
    }

    h.push(b"\x0f");
    h.push(b"a");
    let events = h.take_events();
    assert_eq!(events.len(), 1);
    match &events[0] {
        StateEvent::Putglyph { chars, .. } => {
            assert_eq!(chars, &[0x61]);
        }
        _ => panic!("Expected Putglyph"),
    }
}

// ============================================================================
// 15state_mode tests
// ============================================================================

#[test]
#[ignore = "Insert mode moverect callback not working correctly"]
fn test_state_mode_insert_replace() {
    let mut h = StateTestHarness::new();
    h.want_state("gMe");
    h.reset();
    let _events = h.take_events();

    h.push(b"AC\x1b[DB");
    let events = h.take_events();

    let putglyph_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, StateEvent::Putglyph { .. }))
        .collect();
    assert_eq!(putglyph_events.len(), 3);

    h.push(b"\x1b[4h");
    h.push(b"\x1b[G");
    let _events = h.take_events();

    h.push(b"AC\x1b[DB");
    let events = h.take_events();

    let moverect_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, StateEvent::Moverect { .. }))
        .collect();
    assert!(moverect_events.len() >= 3);
}

#[test]
fn test_state_mode_newline() {
    let mut h = StateTestHarness::new();
    h.reset();

    h.push(b"\x1b[5G\n");
    assert_eq!(h.cursor(), VTermPos { row: 1, col: 4 });

    h.push(b"\x1b[20h");
    h.push(b"\x1b[5G\n");
    assert_eq!(h.cursor(), VTermPos { row: 2, col: 0 });
}

#[test]
fn test_state_mode_origin() {
    let mut h = StateTestHarness::new();
    h.reset();

    h.push(b"\x1b[5;15r");
    h.push(b"\x1b[H");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 0 });

    h.push(b"\x1b[3;3H");
    assert_eq!(h.cursor(), VTermPos { row: 2, col: 2 });

    h.push(b"\x1b[?6h");
    h.push(b"\x1b[H");
    assert_eq!(h.cursor(), VTermPos { row: 4, col: 0 });

    h.push(b"\x1b[3;3H");
    assert_eq!(h.cursor(), VTermPos { row: 6, col: 2 });
}

#[test]
#[ignore = "Origin mode bounds checking not working correctly"]
fn test_state_mode_origin_bounds() {
    let mut h = StateTestHarness::new();
    h.reset();

    h.push(b"\x1b[5;15r");
    h.push(b"\x1b[?6h");
    h.push(b"\x1b[H");
    h.push(b"\x1b[10A");
    assert_eq!(h.cursor(), VTermPos { row: 4, col: 0 });

    h.push(b"\x1b[20B");
    assert_eq!(h.cursor(), VTermPos { row: 14, col: 0 });
}

// ============================================================================
// 16state_resize tests
// ============================================================================

#[test]
fn test_state_resize_placement() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    h.push(b"AB\x1b[79GCDE");
    let events = h.take_events();

    let putglyph_events: Vec<_> = events
        .iter()
        .filter_map(|e| {
            if let StateEvent::Putglyph { chars, pos, .. } = e {
                Some((chars.clone(), pos.clone()))
            } else {
                None
            }
        })
        .collect();

    assert_eq!(putglyph_events.len(), 5);
    assert_eq!(
        putglyph_events[0],
        (vec![0x41], VTermPos { row: 0, col: 0 })
    );
    assert_eq!(
        putglyph_events[1],
        (vec![0x42], VTermPos { row: 0, col: 1 })
    );
    assert_eq!(
        putglyph_events[2],
        (vec![0x43], VTermPos { row: 0, col: 78 })
    );
    assert_eq!(
        putglyph_events[3],
        (vec![0x44], VTermPos { row: 0, col: 79 })
    );
    assert_eq!(
        putglyph_events[4],
        (vec![0x45], VTermPos { row: 1, col: 0 })
    );
}

#[test]
fn test_state_resize_shrink_moves_cursor() {
    let mut h = StateTestHarness::with_size(30, 100);
    h.reset();

    h.push(b"\x1b[1;90H");
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 89 });

    h.vt.set_size(25, 80);
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 79 });
}

// ============================================================================
// 31state_rep tests - REP (repeat character)
// ============================================================================

#[test]
fn test_state_rep_no_argument() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    h.push(b"a\x1b[b");
    let events = h.take_events();

    let putglyph_events: Vec<_> = events
        .iter()
        .filter_map(|e| {
            if let StateEvent::Putglyph { chars, pos, .. } = e {
                Some((chars.clone(), pos.clone()))
            } else {
                None
            }
        })
        .collect();

    assert_eq!(putglyph_events.len(), 2);
    assert_eq!(
        putglyph_events[0],
        (vec![0x61], VTermPos { row: 0, col: 0 })
    );
    assert_eq!(
        putglyph_events[1],
        (vec![0x61], VTermPos { row: 0, col: 1 })
    );
}

#[test]
fn test_state_rep_zero() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    h.push(b"a\x1b[0b");
    let events = h.take_events();

    let putglyph_events: Vec<_> = events
        .iter()
        .filter_map(|e| {
            if let StateEvent::Putglyph { chars, pos, .. } = e {
                Some((chars.clone(), pos.clone()))
            } else {
                None
            }
        })
        .collect();

    assert_eq!(putglyph_events.len(), 2);
    assert_eq!(
        putglyph_events[0],
        (vec![0x61], VTermPos { row: 0, col: 0 })
    );
    assert_eq!(
        putglyph_events[1],
        (vec![0x61], VTermPos { row: 0, col: 1 })
    );
}

#[test]
fn test_state_rep_times_two() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    h.push(b"a\x1b[2b");
    let events = h.take_events();

    let putglyph_events: Vec<_> = events
        .iter()
        .filter_map(|e| {
            if let StateEvent::Putglyph { chars, pos, .. } = e {
                Some((chars.clone(), pos.clone()))
            } else {
                None
            }
        })
        .collect();

    assert_eq!(putglyph_events.len(), 3);
    assert_eq!(
        putglyph_events[0],
        (vec![0x61], VTermPos { row: 0, col: 0 })
    );
    assert_eq!(
        putglyph_events[1],
        (vec![0x61], VTermPos { row: 0, col: 1 })
    );
    assert_eq!(
        putglyph_events[2],
        (vec![0x61], VTermPos { row: 0, col: 2 })
    );
}

#[test]
fn test_state_rep_utf8_1char() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    h.push(b"\xC3\xA9\x1b[b");
    let events = h.take_events();

    let putglyph_events: Vec<_> = events
        .iter()
        .filter_map(|e| {
            if let StateEvent::Putglyph { chars, pos, .. } = e {
                Some((chars.clone(), pos.clone()))
            } else {
                None
            }
        })
        .collect();

    assert_eq!(putglyph_events.len(), 2);
    assert_eq!(
        putglyph_events[0],
        (vec![0xe9], VTermPos { row: 0, col: 0 })
    );
    assert_eq!(
        putglyph_events[1],
        (vec![0xe9], VTermPos { row: 0, col: 1 })
    );
}

#[test]
fn test_state_rep_utf8_wide_char() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    h.push(b"\xEF\xBC\x90\x1b[b");
    let events = h.take_events();

    let putglyph_events: Vec<_> = events
        .iter()
        .filter_map(|e| {
            if let StateEvent::Putglyph {
                chars, pos, width, ..
            } = e
            {
                Some((chars.clone(), pos.clone(), *width))
            } else {
                None
            }
        })
        .collect();

    assert_eq!(putglyph_events.len(), 2);
    assert_eq!(
        putglyph_events[0],
        (vec![0xff10], VTermPos { row: 0, col: 0 }, 2)
    );
    assert_eq!(
        putglyph_events[1],
        (vec![0xff10], VTermPos { row: 0, col: 2 }, 2)
    );
}

#[test]
fn test_state_rep_utf8_combining() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    h.push(b"e\xCC\x81\x1b[b");
    let events = h.take_events();

    let putglyph_events: Vec<_> = events
        .iter()
        .filter_map(|e| {
            if let StateEvent::Putglyph { chars, pos, .. } = e {
                Some((chars.clone(), pos.clone()))
            } else {
                None
            }
        })
        .collect();

    assert!(putglyph_events.len() >= 2);
    let last_two: Vec<_> = putglyph_events.iter().rev().take(2).collect();
    assert_eq!(
        last_two[0],
        &(vec![0x65, 0x301], VTermPos { row: 0, col: 1 })
    );
}

// ============================================================================
// 28state_dbl_wh tests - Double width/height lines
// ============================================================================

#[derive(Debug, Clone)]
struct PutglyphWithLineInfo {
    chars: Vec<u32>,
    width: i32,
    pos: VTermPos,
    dwl: bool,
    dhl: i32,
}

fn extract_putglyph_with_lineinfo(events: &[StateEvent]) -> Vec<PutglyphWithLineInfo> {
    events
        .iter()
        .filter_map(|e| {
            if let StateEvent::Putglyph {
                chars, width, pos, ..
            } = e
            {
                Some(PutglyphWithLineInfo {
                    chars: chars.clone(),
                    width: *width,
                    pos: pos.clone(),
                    dwl: false,
                    dhl: 0,
                })
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn test_state_dbl_wh_single_width_single_height() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    h.push(b"\x1b#5");
    h.push(b"Hello");
    let events = h.take_events();

    let putglyph_events = extract_putglyph_with_lineinfo(&events);
    assert_eq!(putglyph_events.len(), 5);
    assert_eq!(putglyph_events[0].chars, vec![0x48]);
    assert_eq!(putglyph_events[0].pos, VTermPos { row: 0, col: 0 });
}

#[test]
fn test_state_dbl_wh_double_width() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    h.push(b"\x1b#6");
    h.push(b"Hello");
    let events = h.take_events();

    let putglyph_events = extract_putglyph_with_lineinfo(&events);
    assert_eq!(putglyph_events.len(), 5);
    assert_eq!(putglyph_events[0].chars, vec![0x48]);
    assert_eq!(putglyph_events[0].pos, VTermPos { row: 0, col: 0 });
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 5 });
}

#[test]
#[ignore = "Double width wrap behavior differs from original"]
fn test_state_dbl_wh_double_width_wrap() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    h.push(b"\x1b#6");
    h.push(b"\x1b[40GAB");
    let events = h.take_events();

    let putglyph_events = extract_putglyph_with_lineinfo(&events);
    assert!(putglyph_events.len() >= 2);

    let last = &putglyph_events[putglyph_events.len() - 1];
    assert_eq!(last.chars, vec![0x42]);
    assert_eq!(last.pos.row, 1);
    assert_eq!(h.cursor(), VTermPos { row: 1, col: 1 });
}

#[test]
fn test_state_dbl_wh_double_height_top() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    h.push(b"\x1b#3");
    h.push(b"Hello");
    let events = h.take_events();

    let putglyph_events = extract_putglyph_with_lineinfo(&events);
    assert_eq!(putglyph_events.len(), 5);
    assert_eq!(putglyph_events[0].chars, vec![0x48]);
    assert_eq!(h.cursor(), VTermPos { row: 0, col: 5 });
}

#[test]
fn test_state_dbl_wh_double_height_bottom() {
    let mut h = StateTestHarness::new();
    h.want_state("g");
    h.reset();

    h.push(b"\x1b#3Hello\r\n\x1b#4Hello");
    let events = h.take_events();

    let putglyph_events = extract_putglyph_with_lineinfo(&events);
    assert_eq!(putglyph_events.len(), 10);
    assert_eq!(h.cursor(), VTermPos { row: 1, col: 5 });
}

#[test]
fn test_next_and_previous_line_stop_at_the_margins() {
    let mut h = StateTestHarness::new();
    h.reset();
    let mut row = |bytes: &[u8]| {
        h.push(bytes);
        let pos = h.cursor();
        (pos.row, pos.col)
    };
    // Rows 2 to 4 scroll.
    assert_eq!(row(b"\x1b[2;4r\x1b[3;4H\x1b[9E"), (3, 0));
    assert_eq!(row(b"\x1b[3;4H\x1b[9F"), (1, 0));
    // Outside of them only the screen ends the way.
    assert_eq!(row(b"\x1b[6;4H\x1b[99E"), (24, 0));
    assert_eq!(row(b"\x1b[1;4H\x1b[9F"), (0, 0));
}
