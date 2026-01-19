//! Test harness for libvterm-rs
//!
//! This module provides a test harness compatible with the original libvterm
//! test format (.test files).

use std::cell::RefCell;
use std::os::raw::{c_char, c_int, c_void};
use std::rc::Rc;

use libvterm_rs::{
    VTerm, VTermParserCallbacks, VTermStringFragment, vterm_free, vterm_input_write, vterm_new,
    vterm_parser_set_callbacks, vterm_set_utf8,
};

#[derive(Debug, Clone)]
pub enum ParserEvent {
    Text(Vec<u8>),
    Control(u8),
    Escape(String),
    Csi {
        command: char,
        leader: Option<char>,
        args: Vec<i64>,
        intermed: Option<char>,
    },
    Osc {
        command: i32,
        data: String,
        initial: bool,
        final_: bool,
    },
    Dcs {
        command: String,
        data: String,
        initial: bool,
        final_: bool,
    },
    Apc {
        data: String,
        initial: bool,
        final_: bool,
    },
    Pm {
        data: String,
        initial: bool,
        final_: bool,
    },
    Sos {
        data: String,
        initial: bool,
        final_: bool,
    },
}

pub struct TestHarness {
    vt: *mut VTerm,
    events: Rc<RefCell<Vec<ParserEvent>>>,
    callbacks: Box<VTermParserCallbacks>,
}

impl TestHarness {
    pub fn new() -> Self {
        let vt = vterm_new(25, 80);
        let events = Rc::new(RefCell::new(Vec::new()));

        let callbacks = Box::new(VTermParserCallbacks::default());

        Self {
            vt,
            events,
            callbacks,
        }
    }

    pub fn set_utf8(&mut self, enabled: bool) {
        vterm_set_utf8(self.vt, if enabled { 1 } else { 0 });
    }

    pub fn want_parser(&mut self) {
        let events = Rc::clone(&self.events);

        // Store events pointer in a Box that we'll leak for the callback
        let events_ptr = Box::into_raw(Box::new(events));

        self.callbacks = Box::new(VTermParserCallbacks {
            text: Some(parser_text_cb),
            control: Some(parser_control_cb),
            escape: Some(parser_escape_cb),
            csi: Some(parser_csi_cb),
            osc: Some(parser_osc_cb),
            dcs: Some(parser_dcs_cb),
            apc: Some(parser_apc_cb),
            pm: Some(parser_pm_cb),
            sos: Some(parser_sos_cb),
            resize: None,
        });

        vterm_parser_set_callbacks(
            self.vt,
            self.callbacks.as_ref() as *const VTermParserCallbacks,
            events_ptr as *mut c_void,
        );
    }

    pub fn push(&mut self, data: &[u8]) {
        vterm_input_write(self.vt, data.as_ptr() as *const c_char, data.len());
    }

    pub fn push_str(&mut self, s: &str) {
        self.push(s.as_bytes());
    }

    pub fn take_events(&mut self) -> Vec<ParserEvent> {
        std::mem::take(&mut *self.events.borrow_mut())
    }

    pub fn events(&self) -> Vec<ParserEvent> {
        self.events.borrow().clone()
    }
}

impl Drop for TestHarness {
    fn drop(&mut self) {
        vterm_free(self.vt);
    }
}

impl Default for TestHarness {
    fn default() -> Self {
        Self::new()
    }
}

// Parser callbacks
unsafe extern "C" fn parser_text_cb(bytes: *const c_char, len: usize, user: *mut c_void) -> c_int {
    unsafe {
        let events = &*(user as *const Rc<RefCell<Vec<ParserEvent>>>);
        let slice = std::slice::from_raw_parts(bytes as *const u8, len);

        // Split on control characters like the C harness does
        let mut i = 0;
        while i < slice.len() {
            let b = slice[i];
            if b < 0x20 || b == 0x7f || (b >= 0x80 && b < 0xa0) {
                break;
            }
            i += 1;
        }

        if i > 0 {
            events
                .borrow_mut()
                .push(ParserEvent::Text(slice[..i].to_vec()));
        }

        i as c_int
    }
}

unsafe extern "C" fn parser_control_cb(control: u8, user: *mut c_void) -> c_int {
    unsafe {
        let events = &*(user as *const Rc<RefCell<Vec<ParserEvent>>>);
        events.borrow_mut().push(ParserEvent::Control(control));
        1
    }
}

unsafe extern "C" fn parser_escape_cb(
    bytes: *const c_char,
    len: usize,
    user: *mut c_void,
) -> c_int {
    unsafe {
        let events = &*(user as *const Rc<RefCell<Vec<ParserEvent>>>);
        let slice = std::slice::from_raw_parts(bytes as *const u8, len);

        // Check if we need more bytes
        if !slice.is_empty() && slice[0] >= 0x20 && slice[0] < 0x30 && len < 2 {
            return -1;
        }

        let s = String::from_utf8_lossy(slice).to_string();
        events.borrow_mut().push(ParserEvent::Escape(s));
        len as c_int
    }
}

unsafe extern "C" fn parser_csi_cb(
    leader: *const c_char,
    args: *const i64,
    argcount: c_int,
    intermed: *const c_char,
    command: c_char,
    user: *mut c_void,
) -> c_int {
    unsafe {
        let events = &*(user as *const Rc<RefCell<Vec<ParserEvent>>>);

        let leader_char = if !leader.is_null() {
            let b = *leader as u8;
            if b != 0 { Some(b as char) } else { None }
        } else {
            None
        };

        let intermed_char = if !intermed.is_null() {
            let b = *intermed as u8;
            if b != 0 { Some(b as char) } else { None }
        } else {
            None
        };

        let args_slice = if argcount > 0 && !args.is_null() {
            std::slice::from_raw_parts(args, argcount as usize)
        } else {
            &[]
        };

        events.borrow_mut().push(ParserEvent::Csi {
            command: command as u8 as char,
            leader: leader_char,
            args: args_slice.to_vec(),
            intermed: intermed_char,
        });

        1
    }
}

unsafe extern "C" fn parser_osc_cb(
    command: c_int,
    frag: VTermStringFragment,
    user: *mut c_void,
) -> c_int {
    unsafe {
        let events = &*(user as *const Rc<RefCell<Vec<ParserEvent>>>);

        let data = if !frag.str_.is_null() && frag.len > 0 {
            let slice = std::slice::from_raw_parts(frag.str_ as *const u8, frag.len);
            String::from_utf8_lossy(slice).to_string()
        } else {
            String::new()
        };

        events.borrow_mut().push(ParserEvent::Osc {
            command,
            data,
            initial: frag.initial,
            final_: frag.final_,
        });

        1
    }
}

unsafe extern "C" fn parser_dcs_cb(
    command: *const c_char,
    commandlen: usize,
    frag: VTermStringFragment,
    user: *mut c_void,
) -> c_int {
    unsafe {
        let events = &*(user as *const Rc<RefCell<Vec<ParserEvent>>>);

        let cmd = if !command.is_null() && commandlen > 0 {
            let slice = std::slice::from_raw_parts(command as *const u8, commandlen);
            String::from_utf8_lossy(slice).to_string()
        } else {
            String::new()
        };

        let data = if !frag.str_.is_null() && frag.len > 0 {
            let slice = std::slice::from_raw_parts(frag.str_ as *const u8, frag.len);
            String::from_utf8_lossy(slice).to_string()
        } else {
            String::new()
        };

        events.borrow_mut().push(ParserEvent::Dcs {
            command: cmd,
            data,
            initial: frag.initial,
            final_: frag.final_,
        });

        1
    }
}

unsafe extern "C" fn parser_apc_cb(frag: VTermStringFragment, user: *mut c_void) -> c_int {
    unsafe {
        let events = &*(user as *const Rc<RefCell<Vec<ParserEvent>>>);

        let data = if !frag.str_.is_null() && frag.len > 0 {
            let slice = std::slice::from_raw_parts(frag.str_ as *const u8, frag.len);
            String::from_utf8_lossy(slice).to_string()
        } else {
            String::new()
        };

        events.borrow_mut().push(ParserEvent::Apc {
            data,
            initial: frag.initial,
            final_: frag.final_,
        });

        1
    }
}

unsafe extern "C" fn parser_pm_cb(frag: VTermStringFragment, user: *mut c_void) -> c_int {
    unsafe {
        let events = &*(user as *const Rc<RefCell<Vec<ParserEvent>>>);

        let data = if !frag.str_.is_null() && frag.len > 0 {
            let slice = std::slice::from_raw_parts(frag.str_ as *const u8, frag.len);
            String::from_utf8_lossy(slice).to_string()
        } else {
            String::new()
        };

        events.borrow_mut().push(ParserEvent::Pm {
            data,
            initial: frag.initial,
            final_: frag.final_,
        });

        1
    }
}

unsafe extern "C" fn parser_sos_cb(frag: VTermStringFragment, user: *mut c_void) -> c_int {
    unsafe {
        let events = &*(user as *const Rc<RefCell<Vec<ParserEvent>>>);

        let data = if !frag.str_.is_null() && frag.len > 0 {
            let slice = std::slice::from_raw_parts(frag.str_ as *const u8, frag.len);
            String::from_utf8_lossy(slice).to_string()
        } else {
            String::new()
        };

        events.borrow_mut().push(ParserEvent::Sos {
            data,
            initial: frag.initial,
            final_: frag.final_,
        });

        1
    }
}

// ============================================================================
// Parser Tests (from 02parser.test)
// ============================================================================

#[test]
fn test_basic_text() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push_str("hello");
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Text(bytes) => {
            assert_eq!(bytes, &[0x68, 0x65, 0x6c, 0x6c, 0x6f]);
        }
        _ => panic!("Expected Text event"),
    }
}

#[test]
fn test_c0_control() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(&[0x03]);
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Control(c) => assert_eq!(*c, 3),
        _ => panic!("Expected Control event"),
    }
}

#[test]
fn test_c1_8bit() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(&[0x83]);
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Control(c) => assert_eq!(*c, 0x83),
        _ => panic!("Expected Control event"),
    }
}

#[test]
fn test_c1_7bit() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(&[0x1b, 0x43]); // ESC C = 0x83
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Control(c) => assert_eq!(*c, 0x83),
        _ => panic!("Expected Control event"),
    }
}

#[test]
fn test_escape_simple() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(&[0x1b, b'=']);
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Escape(s) => assert_eq!(s, "="),
        _ => panic!("Expected Escape event"),
    }
}

#[test]
fn test_escape_2byte() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(&[0x1b, b'(', b'X']);
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Escape(s) => assert_eq!(s, "(X"),
        _ => panic!("Expected Escape event"),
    }
}

#[test]
fn test_csi_no_args() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(&[0x1b, b'[', b'a']);
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Csi { command, args, .. } => {
            assert_eq!(*command, 'a');
            assert!(args.is_empty() || args.iter().all(|&a| a == libvterm_rs::CSI_ARG_MISSING));
        }
        _ => panic!("Expected Csi event"),
    }
}

#[test]
fn test_csi_one_arg() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(&[0x1b, b'[', b'9', b'b']);
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Csi { command, args, .. } => {
            assert_eq!(*command, 'b');
            assert!(!args.is_empty());
            assert_eq!(args[0] & 0x7FFFFFFF, 9);
        }
        _ => panic!("Expected Csi event"),
    }
}

#[test]
fn test_csi_two_args() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b[3;4c");
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Csi { command, args, .. } => {
            assert_eq!(*command, 'c');
            assert!(args.len() >= 2);
            assert_eq!(args[0] & 0x7FFFFFFF, 3);
            assert_eq!(args[1] & 0x7FFFFFFF, 4);
        }
        _ => panic!("Expected Csi event"),
    }
}

#[test]
fn test_csi_qmark_leader() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b[?2;7f");
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Csi {
            command,
            leader,
            args,
            ..
        } => {
            assert_eq!(*command, 'f');
            assert_eq!(*leader, Some('?'));
            assert!(args.len() >= 2);
        }
        _ => panic!("Expected Csi event"),
    }
}

#[test]
fn test_osc_bel() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b]1;Hello\x07");
    let events = h.take_events();

    assert!(!events.is_empty());
    // Find the final OSC event
    let osc_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, ParserEvent::Osc { .. }))
        .collect();
    assert!(!osc_events.is_empty());

    // Check we got command 1 with "Hello"
    let has_hello = osc_events.iter().any(|e| {
        if let ParserEvent::Osc { command, data, .. } = e {
            *command == 1 && data.contains("Hello")
        } else {
            false
        }
    });
    assert!(has_hello);
}

#[test]
fn test_mixed_text_and_control() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"1\n2");
    let events = h.take_events();

    assert_eq!(events.len(), 3);
    match &events[0] {
        ParserEvent::Text(bytes) => assert_eq!(bytes, &[0x31]),
        _ => panic!("Expected Text event"),
    }
    match &events[1] {
        ParserEvent::Control(c) => assert_eq!(*c, 10),
        _ => panic!("Expected Control event"),
    }
    match &events[2] {
        ParserEvent::Text(bytes) => assert_eq!(bytes, &[0x32]),
        _ => panic!("Expected Text event"),
    }
}

#[test]
fn test_high_bytes() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(&[0xa0, 0xcc, 0xfe]);
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Text(bytes) => assert_eq!(bytes, &[0xa0, 0xcc, 0xfe]),
        _ => panic!("Expected Text event"),
    }
}

#[test]
fn test_csi_subparam() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b[1:2c");
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Csi { command, args, .. } => {
            assert_eq!(*command, 'c');
            assert!(args.len() >= 2);
            assert!(args[0] & 0x80000000 != 0); // CSI_ARG_FLAG_MORE
        }
        _ => panic!("Expected Csi event"),
    }
}

#[test]
fn test_csi_many_digits() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b[678d");
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Csi { command, args, .. } => {
            assert_eq!(*command, 'd');
            assert!(!args.is_empty());
            assert_eq!(args[0] & 0x7FFFFFFF, 678);
        }
        _ => panic!("Expected Csi event"),
    }
}

#[test]
fn test_csi_leading_zero() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b[007e");
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Csi { command, args, .. } => {
            assert_eq!(*command, 'e');
            assert!(!args.is_empty());
            assert_eq!(args[0] & 0x7FFFFFFF, 7);
        }
        _ => panic!("Expected Csi event"),
    }
}

#[test]
fn test_csi_greater_leader() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b[>c");
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Csi {
            command, leader, ..
        } => {
            assert_eq!(*command, 'c');
            assert_eq!(*leader, Some('>'));
        }
        _ => panic!("Expected Csi event"),
    }
}

#[test]
fn test_csi_intermed() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b[12 q");
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Csi {
            command,
            args,
            intermed,
            ..
        } => {
            assert_eq!(*command, 'q');
            assert!(!args.is_empty());
            assert_eq!(args[0] & 0x7FFFFFFF, 12);
            assert_eq!(*intermed, Some(' '));
        }
        _ => panic!("Expected Csi event"),
    }
}

#[test]
fn test_mixed_csi() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"A\x1b[8mB");
    let events = h.take_events();

    assert_eq!(events.len(), 3);
    match &events[0] {
        ParserEvent::Text(bytes) => assert_eq!(bytes, &[0x41]),
        _ => panic!("Expected Text event"),
    }
    match &events[1] {
        ParserEvent::Csi { command, args, .. } => {
            assert_eq!(*command, 'm');
            assert!(!args.is_empty());
            assert_eq!(args[0] & 0x7FFFFFFF, 8);
        }
        _ => panic!("Expected Csi event"),
    }
    match &events[2] {
        ParserEvent::Text(bytes) => assert_eq!(bytes, &[0x42]),
        _ => panic!("Expected Text event"),
    }
}

#[test]
fn test_split_write_escape() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b(");
    let events = h.take_events();
    assert!(events.is_empty());

    h.push(b"Y");
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Escape(s) => assert_eq!(s, "(Y"),
        _ => panic!("Expected Escape event"),
    }
}

#[test]
fn test_escape_cancels_escape() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b(\x1b)Z");
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Escape(s) => assert_eq!(s, ")Z"),
        _ => panic!("Expected Escape event"),
    }
}

#[test]
fn test_can_cancels_escape() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b(\x18AB");
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Text(bytes) => assert_eq!(bytes, &[0x41, 0x42]),
        _ => panic!("Expected Text event"),
    }
}

#[test]
fn test_c0_in_escape() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b(\nX");
    let events = h.take_events();

    assert_eq!(events.len(), 2);
    match &events[0] {
        ParserEvent::Control(c) => assert_eq!(*c, 10),
        _ => panic!("Expected Control event"),
    }
    match &events[1] {
        ParserEvent::Escape(s) => assert_eq!(s, "(X"),
        _ => panic!("Expected Escape event"),
    }
}

#[test]
fn test_split_write_csi() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b");
    let events = h.take_events();
    assert!(events.is_empty());

    h.push(b"[a");
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Csi { command, .. } => assert_eq!(*command, 'a'),
        _ => panic!("Expected Csi event"),
    }
}

#[test]
fn test_escape_cancels_csi() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b[123\x1b9");
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Escape(s) => assert_eq!(s, "9"),
        _ => panic!("Expected Escape event"),
    }
}

#[test]
fn test_can_cancels_csi() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b[12\x18AB");
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Text(bytes) => assert_eq!(bytes, &[0x41, 0x42]),
        _ => panic!("Expected Text event"),
    }
}

#[test]
fn test_c0_in_csi() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b[12\n;3X");
    let events = h.take_events();

    assert_eq!(events.len(), 2);
    match &events[0] {
        ParserEvent::Control(c) => assert_eq!(*c, 10),
        _ => panic!("Expected Control event"),
    }
    match &events[1] {
        ParserEvent::Csi { command, args, .. } => {
            assert_eq!(*command, 'X');
            assert!(args.len() >= 2);
            assert_eq!(args[0] & 0x7FFFFFFF, 12);
            assert_eq!(args[1] & 0x7FFFFFFF, 3);
        }
        _ => panic!("Expected Csi event"),
    }
}

#[test]
fn test_osc_st_7bit() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b]1;Hello\x1b\\");
    let events = h.take_events();

    let osc_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, ParserEvent::Osc { .. }))
        .collect();
    assert!(!osc_events.is_empty());

    let has_hello = osc_events.iter().any(|e| {
        if let ParserEvent::Osc { command, data, .. } = e {
            *command == 1 && data.contains("Hello")
        } else {
            false
        }
    });
    assert!(has_hello);
}

#[test]
fn test_osc_st_8bit() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x9d1;Hello\x9c");
    let events = h.take_events();

    let osc_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, ParserEvent::Osc { .. }))
        .collect();
    assert!(!osc_events.is_empty());

    let has_hello = osc_events.iter().any(|e| {
        if let ParserEvent::Osc { command, data, .. } = e {
            *command == 1 && data.contains("Hello")
        } else {
            false
        }
    });
    assert!(has_hello);
}

#[test]
fn test_osc_in_parts() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b]52;abc");
    let events = h.take_events();
    assert!(!events.is_empty());

    h.push(b"def");
    let events2 = h.take_events();

    h.push(b"ghi\x1b\\");
    let events3 = h.take_events();

    let all_data: String = events
        .iter()
        .chain(events2.iter())
        .chain(events3.iter())
        .filter_map(|e| {
            if let ParserEvent::Osc { data, .. } = e {
                Some(data.clone())
            } else {
                None
            }
        })
        .collect();

    assert!(all_data.contains("abc"));
    assert!(all_data.contains("def"));
    assert!(all_data.contains("ghi"));
}

#[test]
fn test_dcs_bel() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    // DCS: ESC P starts DCS, H (0x48) is command byte (0x40-0x7e), "ello" is data
    h.push(b"\x1bPHello\x07");
    let events = h.take_events();

    let dcs_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, ParserEvent::Dcs { .. }))
        .collect();
    assert!(!dcs_events.is_empty());

    // Check we got DCS with command "H" and data "ello"
    let has_data = dcs_events.iter().any(|e| {
        if let ParserEvent::Dcs { command, data, .. } = e {
            command == "H" && data.contains("ello")
        } else {
            false
        }
    });
    assert!(has_data);
}

#[test]
fn test_dcs_st_7bit() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1bPHello\x1b\\");
    let events = h.take_events();

    let dcs_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, ParserEvent::Dcs { .. }))
        .collect();
    assert!(!dcs_events.is_empty());

    let has_data = dcs_events.iter().any(|e| {
        if let ParserEvent::Dcs { command, data, .. } = e {
            command == "H" && data.contains("ello")
        } else {
            false
        }
    });
    assert!(has_data);
}

#[test]
fn test_dcs_st_8bit() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    // 8-bit DCS (0x90) followed by command and data
    h.push(b"\x90Hello\x9c");
    let events = h.take_events();

    let dcs_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, ParserEvent::Dcs { .. }))
        .collect();
    assert!(!dcs_events.is_empty());

    let has_data = dcs_events.iter().any(|e| {
        if let ParserEvent::Dcs { command, data, .. } = e {
            command == "H" && data.contains("ello")
        } else {
            false
        }
    });
    assert!(has_data);
}

#[test]
fn test_apc_bel() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b_Hello\x07");
    let events = h.take_events();

    let apc_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, ParserEvent::Apc { .. }))
        .collect();
    assert!(!apc_events.is_empty());

    let has_hello = apc_events.iter().any(|e| {
        if let ParserEvent::Apc { data, .. } = e {
            data.contains("Hello")
        } else {
            false
        }
    });
    assert!(has_hello);
}

#[test]
fn test_apc_st_7bit() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b_Hello\x1b\\");
    let events = h.take_events();

    let apc_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, ParserEvent::Apc { .. }))
        .collect();
    assert!(!apc_events.is_empty());

    let has_hello = apc_events.iter().any(|e| {
        if let ParserEvent::Apc { data, .. } = e {
            data.contains("Hello")
        } else {
            false
        }
    });
    assert!(has_hello);
}

#[test]
fn test_apc_st_8bit() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x9fHello\x9c");
    let events = h.take_events();

    let apc_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, ParserEvent::Apc { .. }))
        .collect();
    assert!(!apc_events.is_empty());

    let has_hello = apc_events.iter().any(|e| {
        if let ParserEvent::Apc { data, .. } = e {
            data.contains("Hello")
        } else {
            false
        }
    });
    assert!(has_hello);
}

#[test]
fn test_pm_bel() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b^Hello\x07");
    let events = h.take_events();

    let pm_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, ParserEvent::Pm { .. }))
        .collect();
    assert!(!pm_events.is_empty());

    let has_hello = pm_events.iter().any(|e| {
        if let ParserEvent::Pm { data, .. } = e {
            data.contains("Hello")
        } else {
            false
        }
    });
    assert!(has_hello);
}

#[test]
fn test_pm_st_7bit() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b^Hello\x1b\\");
    let events = h.take_events();

    let pm_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, ParserEvent::Pm { .. }))
        .collect();
    assert!(!pm_events.is_empty());

    let has_hello = pm_events.iter().any(|e| {
        if let ParserEvent::Pm { data, .. } = e {
            data.contains("Hello")
        } else {
            false
        }
    });
    assert!(has_hello);
}

#[test]
fn test_pm_st_8bit() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x9eHello\x9c");
    let events = h.take_events();

    let pm_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, ParserEvent::Pm { .. }))
        .collect();
    assert!(!pm_events.is_empty());

    let has_hello = pm_events.iter().any(|e| {
        if let ParserEvent::Pm { data, .. } = e {
            data.contains("Hello")
        } else {
            false
        }
    });
    assert!(has_hello);
}

#[test]
fn test_sos_bel() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1bXHello\x07");
    let events = h.take_events();

    let sos_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, ParserEvent::Sos { .. }))
        .collect();
    assert!(!sos_events.is_empty());

    let has_hello = sos_events.iter().any(|e| {
        if let ParserEvent::Sos { data, .. } = e {
            data.contains("Hello")
        } else {
            false
        }
    });
    assert!(has_hello);
}

#[test]
fn test_sos_st_7bit() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1bXHello\x1b\\");
    let events = h.take_events();

    let sos_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, ParserEvent::Sos { .. }))
        .collect();
    assert!(!sos_events.is_empty());

    let has_hello = sos_events.iter().any(|e| {
        if let ParserEvent::Sos { data, .. } = e {
            data.contains("Hello")
        } else {
            false
        }
    });
    assert!(has_hello);
}

#[test]
fn test_sos_st_8bit() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x98Hello\x9c");
    let events = h.take_events();

    let sos_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, ParserEvent::Sos { .. }))
        .collect();
    assert!(!sos_events.is_empty());

    let has_hello = sos_events.iter().any(|e| {
        if let ParserEvent::Sos { data, .. } = e {
            data.contains("Hello")
        } else {
            false
        }
    });
    assert!(has_hello);
}

#[test]
fn test_sos_contains_c0() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1bXABC\x01DEF\x1b\\");
    let events = h.take_events();

    let sos_events: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, ParserEvent::Sos { .. }))
        .collect();
    assert!(!sos_events.is_empty());

    let all_data: String = sos_events
        .iter()
        .filter_map(|e| {
            if let ParserEvent::Sos { data, .. } = e {
                Some(data.clone())
            } else {
                None
            }
        })
        .collect();

    assert!(all_data.contains("ABC"));
    assert!(all_data.contains("DEF"));
}

#[test]
fn test_nul_ignored_in_csi() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b[12\x003m");
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Csi { command, args, .. } => {
            assert_eq!(*command, 'm');
            assert!(!args.is_empty());
            assert_eq!(args[0] & 0x7FFFFFFF, 123);
        }
        _ => panic!("Expected Csi event"),
    }
}

#[test]
fn test_del_ignored_in_csi() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"\x1b[12\x7f3m");
    let events = h.take_events();

    assert_eq!(events.len(), 1);
    match &events[0] {
        ParserEvent::Csi { command, args, .. } => {
            assert_eq!(*command, 'm');
            assert!(!args.is_empty());
            assert_eq!(args[0] & 0x7FFFFFFF, 123);
        }
        _ => panic!("Expected Csi event"),
    }
}

#[test]
fn test_del_inside_text() {
    let mut h = TestHarness::new();
    h.set_utf8(false);
    h.want_parser();

    h.push(b"AB\x7fC");
    let events = h.take_events();

    assert_eq!(events.len(), 2);
    match &events[0] {
        ParserEvent::Text(bytes) => assert_eq!(bytes, &[0x41, 0x42]),
        _ => panic!("Expected Text event"),
    }
    match &events[1] {
        ParserEvent::Text(bytes) => assert_eq!(bytes, &[0x43]),
        _ => panic!("Expected Text event"),
    }
}
