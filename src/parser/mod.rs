//! Parser for VT escape sequences
//!
//! This module implements the state machine for parsing ANSI/VT escape sequences.

#![allow(clippy::not_unsafe_ptr_arg_deref)]
#![allow(clippy::manual_range_contains)]
#![allow(clippy::collapsible_if)]
#![allow(clippy::needless_return)]
#![allow(clippy::needless_range_loop)]
#![allow(clippy::implicit_saturating_sub)]

use std::os::raw::{c_char, c_int};

use crate::types::VTermStringFragment;
use crate::vterm::{
    VTerm, VTermParserState, CSI_ARGS_MAX, CSI_ARG_FLAG_MORE, CSI_ARG_LIMIT, CSI_ARG_MISSING,
    CSI_LEADER_MAX, INTERMED_MAX,
};

// C1 control codes
const C1_DCS: u8 = 0x90;
const C1_SOS: u8 = 0x98;
const C1_CSI: u8 = 0x9b;
const C1_ST: u8 = 0x9c;
const C1_OSC: u8 = 0x9d;
const C1_PM: u8 = 0x9e;
const C1_APC: u8 = 0x9f;

#[inline]
#[inline(always)]
fn is_intermed(c: u8) -> bool {
    c >= 0x20 && c <= 0x2f
}

impl VTerm {
    #[inline]
    fn do_control(&mut self, control: u8) {
        let parser = &self.parser;
        if let Some(callbacks) = unsafe { parser.callbacks.as_ref() } {
            if let Some(control_cb) = callbacks.control {
                unsafe {
                    if control_cb(control, parser.cbdata) != 0 {
                        return;
                    }
                }
            }
        }
    }

    #[inline]
    fn do_csi(&mut self, command: u8) {
        let parser = &self.parser;
        if let Some(callbacks) = unsafe { parser.callbacks.as_ref() } {
            if let Some(csi_cb) = callbacks.csi {
                let leader_ptr = if parser.csi.leaderlen > 0 {
                    parser.csi.leader.as_ptr()
                } else {
                    std::ptr::null()
                };
                let intermed_ptr = if parser.intermedlen > 0 {
                    parser.intermed.as_ptr()
                } else {
                    std::ptr::null()
                };
                unsafe {
                    csi_cb(
                        leader_ptr,
                        parser.csi.args.as_ptr(),
                        parser.csi.argi,
                        intermed_ptr,
                        command as c_char,
                        parser.cbdata,
                    );
                }
            }
        }
    }

    #[inline]
    fn do_escape(&mut self, command: u8) {
        let mut seq = [0u8; INTERMED_MAX + 1];
        let len = self.parser.intermedlen as usize;

        if len > 0 {
            let src = unsafe {
                std::slice::from_raw_parts(self.parser.intermed.as_ptr() as *const u8, len)
            };
            seq[..len].copy_from_slice(src);
        }
        seq[len] = command;
        let total_len = len + 1;

        let parser = &self.parser;
        if let Some(callbacks) = unsafe { parser.callbacks.as_ref() } {
            if let Some(escape_cb) = callbacks.escape {
                unsafe {
                    escape_cb(seq.as_ptr() as *const c_char, total_len, parser.cbdata);
                }
            }
        }
    }

    #[inline]
    fn string_fragment(&mut self, str_ptr: *const u8, len: usize, final_: bool) {
        let frag = VTermStringFragment {
            str_: str_ptr as *const c_char,
            len,
            initial: self.parser.string_initial,
            final_,
        };

        let parser = &self.parser;
        if let Some(callbacks) = unsafe { parser.callbacks.as_ref() } {
            match parser.state {
                VTermParserState::Osc => {
                    if let Some(osc_cb) = callbacks.osc {
                        unsafe {
                            osc_cb(parser.osc.command, frag, parser.cbdata);
                        }
                    }
                }
                VTermParserState::Dcs => {
                    if let Some(dcs_cb) = callbacks.dcs {
                        unsafe {
                            dcs_cb(
                                parser.dcs.command.as_ptr(),
                                parser.dcs.commandlen as usize,
                                frag,
                                parser.cbdata,
                            );
                        }
                    }
                }
                VTermParserState::Apc => {
                    if let Some(apc_cb) = callbacks.apc {
                        unsafe {
                            apc_cb(frag, parser.cbdata);
                        }
                    }
                }
                VTermParserState::Pm => {
                    if let Some(pm_cb) = callbacks.pm {
                        unsafe {
                            pm_cb(frag, parser.cbdata);
                        }
                    }
                }
                VTermParserState::Sos => {
                    if let Some(sos_cb) = callbacks.sos {
                        unsafe {
                            sos_cb(frag, parser.cbdata);
                        }
                    }
                }
                _ => {}
            }
        }

        self.parser.string_initial = false;
    }

    /// Process input bytes through the parser
    pub fn input_write(&mut self, bytes: &[u8]) -> usize {
        let len = bytes.len();
        let mut pos = 0usize;

        // Track start of string data for string states
        let mut string_start: Option<usize> = match self.parser.state {
            VTermParserState::Osc
            | VTermParserState::Dcs
            | VTermParserState::Apc
            | VTermParserState::Pm
            | VTermParserState::Sos => Some(0),
            _ => None,
        };

        while pos < len {
            let c = bytes[pos];
            let c1_allowed = !self.mode.utf8;

            // NUL, DEL
            if c == 0x00 || c == 0x7f {
                if self.parser.state.is_string_state() {
                    if let Some(start) = string_start {
                        let str_len = pos - start;
                        self.string_fragment(bytes[start..].as_ptr(), str_len, false);
                    }
                    string_start = Some(pos + 1);
                }
                if self.parser.emit_nul {
                    self.do_control(c);
                }
                pos += 1;
                continue;
            }

            // CAN, SUB
            if c == 0x18 || c == 0x1a {
                self.parser.in_esc = false;
                self.parser.state = VTermParserState::Normal;
                string_start = None;
                if self.parser.emit_nul {
                    self.do_control(c);
                }
                pos += 1;
                continue;
            }

            // ESC
            if c == 0x1b {
                self.parser.intermedlen = 0;
                if !self.parser.state.is_string_state() {
                    self.parser.state = VTermParserState::Normal;
                }
                self.parser.in_esc = true;
                pos += 1;
                continue;
            }

            // BEL can stand for ST in string states
            if c == 0x07 && self.parser.state.is_string_state() {
                // fallthrough to string state handling
            } else if c < 0x20 {
                // Other C0 controls
                if self.parser.state == VTermParserState::Sos {
                    // All other C0s permitted in SOS
                    pos += 1;
                    continue;
                }

                if self.parser.state.is_string_state() {
                    if let Some(start) = string_start {
                        let str_len = pos - start;
                        self.string_fragment(bytes[start..].as_ptr(), str_len, false);
                    }
                }
                self.do_control(c);
                if self.parser.state.is_string_state() {
                    string_start = Some(pos + 1);
                }
                pos += 1;
                continue;
            }

            let mut c = c;
            let mut c1_allowed = c1_allowed;
            let mut string_len = string_start.map(|s| pos - s).unwrap_or(0);

            if self.parser.in_esc {
                // Hoist ESC letter into C1 if not in string mode
                // Always accept ESC \ == ST even in string mode
                if self.parser.intermedlen == 0
                    && c >= 0x40
                    && c < 0x60
                    && (!self.parser.state.is_string_state() || c == 0x5c)
                {
                    c += 0x40;
                    c1_allowed = true;
                    if string_len > 0 {
                        string_len -= 1;
                    }
                    self.parser.in_esc = false;
                } else {
                    string_start = None;
                    self.parser.state = VTermParserState::Normal;
                }
            }

            match self.parser.state {
                VTermParserState::CsiLeader => {
                    // Extract leader bytes 0x3c to 0x3f
                    if c >= 0x3c && c <= 0x3f {
                        if (self.parser.csi.leaderlen as usize) < CSI_LEADER_MAX - 1 {
                            self.parser.csi.leader[self.parser.csi.leaderlen as usize] =
                                c as c_char;
                            self.parser.csi.leaderlen += 1;
                        }
                        pos += 1;
                        continue;
                    }

                    // Terminate leader
                    self.parser.csi.leader[self.parser.csi.leaderlen as usize] = 0;
                    self.parser.csi.argi = 0;
                    self.parser.csi.args[0] = CSI_ARG_MISSING;
                    self.parser.state = VTermParserState::CsiArgs;
                    // fallthrough to CsiArgs
                    self.handle_csi_args(c, &mut pos, &mut string_start, bytes);
                    continue;
                }

                VTermParserState::CsiArgs => {
                    self.handle_csi_args(c, &mut pos, &mut string_start, bytes);
                    continue;
                }

                VTermParserState::CsiIntermed => {
                    if is_intermed(c) {
                        if (self.parser.intermedlen as usize) < INTERMED_MAX - 1 {
                            self.parser.intermed[self.parser.intermedlen as usize] = c as c_char;
                            self.parser.intermedlen += 1;
                        }
                        pos += 1;
                        continue;
                    } else if c == 0x1b {
                        // ESC in CSI cancels
                    } else if c >= 0x40 && c <= 0x7e {
                        self.parser.intermed[self.parser.intermedlen as usize] = 0;
                        self.do_csi(c);
                    }
                    // else invalid CSI
                    self.parser.state = VTermParserState::Normal;
                    string_start = None;
                    pos += 1;
                    continue;
                }

                VTermParserState::OscCommand => {
                    // Numerical value of command
                    if c >= b'0' && c <= b'9' {
                        let command = self.parser.osc.command.max(0);
                        self.parser.osc.command =
                            command.saturating_mul(10).saturating_add((c - b'0') as c_int);
                        pos += 1;
                        continue;
                    }
                    if c == b';' {
                        self.parser.state = VTermParserState::Osc;
                        string_start = Some(pos + 1);
                        pos += 1;
                        continue;
                    }
                    // fallthrough - start string at current position
                    string_start = Some(pos);
                    string_len = 0;
                    self.parser.state = VTermParserState::Osc;
                    // Handle string state
                    if c == 0x07 || (c1_allowed && c == C1_ST) {
                        if let Some(start) = string_start {
                            self.string_fragment(bytes[start..].as_ptr(), string_len, true);
                        }
                        self.parser.state = VTermParserState::Normal;
                        string_start = None;
                    }
                    pos += 1;
                    continue;
                }

                VTermParserState::DcsCommand => {
                    if (self.parser.dcs.commandlen as usize) < CSI_LEADER_MAX {
                        self.parser.dcs.command[self.parser.dcs.commandlen as usize] = c as c_char;
                        self.parser.dcs.commandlen += 1;
                    }
                    if c >= 0x40 && c <= 0x7e {
                        string_start = Some(pos + 1);
                        self.parser.state = VTermParserState::Dcs;
                    }
                    pos += 1;
                    continue;
                }

                VTermParserState::Osc
                | VTermParserState::Dcs
                | VTermParserState::Apc
                | VTermParserState::Pm
                | VTermParserState::Sos => {
                    if c == 0x07 || (c1_allowed && c == C1_ST) {
                        if let Some(start) = string_start {
                            self.string_fragment(bytes[start..].as_ptr(), string_len, true);
                        }
                        self.parser.state = VTermParserState::Normal;
                        string_start = None;
                    }
                    pos += 1;
                    continue;
                }

                VTermParserState::Normal => {
                    if self.parser.in_esc {
                        if is_intermed(c) {
                            if (self.parser.intermedlen as usize) < INTERMED_MAX - 1 {
                                self.parser.intermed[self.parser.intermedlen as usize] =
                                    c as c_char;
                                self.parser.intermedlen += 1;
                            }
                        } else if c >= 0x30 && c < 0x7f {
                            self.do_escape(c);
                            self.parser.in_esc = false;
                            self.parser.state = VTermParserState::Normal;
                            string_start = None;
                        }
                        pos += 1;
                        continue;
                    }

                    if c1_allowed && c >= 0x80 && c < 0xa0 {
                        match c {
                            C1_DCS => {
                                self.parser.string_initial = true;
                                self.parser.dcs.commandlen = 0;
                                self.parser.state = VTermParserState::DcsCommand;
                                string_start = None;
                            }
                            C1_SOS => {
                                self.parser.string_initial = true;
                                self.parser.state = VTermParserState::Sos;
                                string_start = Some(pos + 1);
                            }
                            C1_CSI => {
                                self.parser.csi.leaderlen = 0;
                                self.parser.state = VTermParserState::CsiLeader;
                                string_start = None;
                            }
                            C1_OSC => {
                                self.parser.osc.command = -1;
                                self.parser.string_initial = true;
                                string_start = Some(pos + 1);
                                self.parser.state = VTermParserState::OscCommand;
                            }
                            C1_PM => {
                                self.parser.string_initial = true;
                                self.parser.state = VTermParserState::Pm;
                                string_start = Some(pos + 1);
                            }
                            C1_APC => {
                                self.parser.string_initial = true;
                                self.parser.state = VTermParserState::Apc;
                                string_start = Some(pos + 1);
                            }
                            _ => {
                                self.do_control(c);
                            }
                        }
                        pos += 1;
                        continue;
                    }

                    // Regular text
                    let mut eaten = 0usize;
                    let parser = &self.parser;
                    if let Some(callbacks) = unsafe { parser.callbacks.as_ref() } {
                        if let Some(text_cb) = callbacks.text {
                            let remaining = &bytes[pos..];
                            unsafe {
                                eaten = text_cb(
                                    remaining.as_ptr() as *const c_char,
                                    remaining.len(),
                                    parser.cbdata,
                                ) as usize;
                            }
                        }
                    }

                    if eaten == 0 {
                        // Force progress
                        eaten = 1;
                    }

                    pos += eaten;
                    continue;
                }
            }
        }

        // Handle remaining string data
        if let Some(start) = string_start {
            let mut string_len = len - start;
            if self.parser.in_esc && string_len > 0 {
                string_len -= 1;
            }
            self.string_fragment(bytes[start..].as_ptr(), string_len, false);
        }

        len
    }

    fn handle_csi_args(
        &mut self,
        c: u8,
        pos: &mut usize,
        string_start: &mut Option<usize>,
        _bytes: &[u8],
    ) {
        let argi = self.parser.csi.argi as usize;
        // Numerical value of argument
        if c >= b'0' && c <= b'9' {
            // Arguments that do not fit are left out.
            if let Some(arg) = self.parser.csi.args.get_mut(argi) {
                let value = if *arg == CSI_ARG_MISSING { 0 } else { *arg };
                *arg = (value * 10 + (c - b'0') as i64).min(CSI_ARG_LIMIT);
            }
            *pos += 1;
            return;
        }

        let mut c = c;
        if c == b':' {
            if let Some(arg) = self.parser.csi.args.get_mut(argi) {
                *arg |= CSI_ARG_FLAG_MORE as i64;
            }
            c = b';';
        }

        if c == b';' {
            if argi < CSI_ARGS_MAX {
                self.parser.csi.argi += 1;
            }
            if let Some(arg) = self.parser.csi.args.get_mut(argi + 1) {
                *arg = CSI_ARG_MISSING;
            }
            *pos += 1;
            return;
        }

        // Transition to intermed state
        if argi < CSI_ARGS_MAX {
            self.parser.csi.argi += 1;
        }
        self.parser.intermedlen = 0;
        self.parser.state = VTermParserState::CsiIntermed;

        // Handle intermed character
        if is_intermed(c) {
            if (self.parser.intermedlen as usize) < INTERMED_MAX - 1 {
                self.parser.intermed[self.parser.intermedlen as usize] = c as c_char;
                self.parser.intermedlen += 1;
            }
            *pos += 1;
            return;
        } else if c == 0x1b {
            // ESC in CSI cancels
        } else if c >= 0x40 && c <= 0x7e {
            self.parser.intermed[self.parser.intermedlen as usize] = 0;
            self.do_csi(c);
        }
        // else invalid CSI

        self.parser.state = VTermParserState::Normal;
        *string_start = None;
        *pos += 1;
    }
}

// FFI function
#[unsafe(no_mangle)]
pub extern "C" fn vterm_input_write(vt: *mut VTerm, bytes: *const c_char, len: usize) -> usize {
    if vt.is_null() || bytes.is_null() {
        return 0;
    }
    unsafe {
        let slice = std::slice::from_raw_parts(bytes as *const u8, len);
        (*vt).input_write(slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vterm::VTermParserCallbacks;

    struct TestCallbackData {
        text_calls: Vec<String>,
        control_calls: Vec<u8>,
        escape_calls: Vec<String>,
        csi_calls: Vec<(Option<String>, Vec<i64>, Option<String>, char)>,
        osc_calls: Vec<(i32, String, bool, bool)>,
    }

    impl TestCallbackData {
        fn new() -> Self {
            Self {
                text_calls: Vec::new(),
                control_calls: Vec::new(),
                escape_calls: Vec::new(),
                csi_calls: Vec::new(),
                osc_calls: Vec::new(),
            }
        }
    }

    unsafe extern "C" fn test_text_cb(
        bytes: *const c_char,
        len: usize,
        user: *mut std::ffi::c_void,
    ) -> c_int {
        unsafe {
            let data = &mut *(user as *mut TestCallbackData);
            let slice = std::slice::from_raw_parts(bytes as *const u8, len);

            let mut end = 0;
            for (i, &b) in slice.iter().enumerate() {
                if b < 0x20 || b == 0x7f || b == 0x1b {
                    break;
                }
                end = i + 1;
            }

            if end > 0 {
                let text = String::from_utf8_lossy(&slice[..end]).to_string();
                data.text_calls.push(text);
            }

            end as c_int
        }
    }

    unsafe extern "C" fn test_control_cb(control: u8, user: *mut std::ffi::c_void) -> c_int {
        unsafe {
            let data = &mut *(user as *mut TestCallbackData);
            data.control_calls.push(control);
            1
        }
    }

    unsafe extern "C" fn test_escape_cb(
        bytes: *const c_char,
        len: usize,
        user: *mut std::ffi::c_void,
    ) -> c_int {
        unsafe {
            let data = &mut *(user as *mut TestCallbackData);
            let slice = std::slice::from_raw_parts(bytes as *const u8, len);
            let s = String::from_utf8_lossy(slice).to_string();
            data.escape_calls.push(s);
            1
        }
    }

    unsafe extern "C" fn test_csi_cb(
        leader: *const c_char,
        args: *const i64,
        argcount: c_int,
        intermed: *const c_char,
        command: c_char,
        user: *mut std::ffi::c_void,
    ) -> c_int {
        unsafe {
            let data = &mut *(user as *mut TestCallbackData);

            let leader_str = if leader.is_null() {
                None
            } else {
                let mut len = 0;
                while *leader.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(leader as *const u8, len);
                Some(String::from_utf8_lossy(slice).to_string())
            };

            let args_vec: Vec<i64> = std::slice::from_raw_parts(args, argcount as usize).to_vec();

            let intermed_str = if intermed.is_null() {
                None
            } else {
                let mut len = 0;
                while *intermed.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(intermed as *const u8, len);
                Some(String::from_utf8_lossy(slice).to_string())
            };

            data.csi_calls
                .push((leader_str, args_vec, intermed_str, command as u8 as char));
            1
        }
    }

    unsafe extern "C" fn test_osc_cb(
        command: c_int,
        frag: VTermStringFragment,
        user: *mut std::ffi::c_void,
    ) -> c_int {
        unsafe {
            let data = &mut *(user as *mut TestCallbackData);
            let slice = std::slice::from_raw_parts(frag.str_ as *const u8, frag.len);
            let s = String::from_utf8_lossy(slice).to_string();
            data.osc_calls.push((command, s, frag.initial, frag.final_));
            1
        }
    }

    fn create_test_callbacks() -> VTermParserCallbacks {
        VTermParserCallbacks {
            text: Some(test_text_cb),
            control: Some(test_control_cb),
            escape: Some(test_escape_cb),
            csi: Some(test_csi_cb),
            osc: Some(test_osc_cb),
            ..Default::default()
        }
    }

    #[test]
    fn test_plain_text() {
        let mut vt = VTerm::new(24, 80);
        let mut data = TestCallbackData::new();
        let callbacks = create_test_callbacks();

        vt.parser_set_callbacks(&callbacks, &mut data as *mut _ as *mut std::ffi::c_void);

        vt.input_write(b"Hello World");

        assert_eq!(data.text_calls.len(), 1);
        assert_eq!(data.text_calls[0], "Hello World");
    }

    #[test]
    fn test_control_characters() {
        let mut vt = VTerm::new(24, 80);
        let mut data = TestCallbackData::new();
        let callbacks = create_test_callbacks();

        vt.parser_set_callbacks(&callbacks, &mut data as *mut _ as *mut std::ffi::c_void);

        // Bell, Backspace, Tab, Newline, Carriage Return
        vt.input_write(b"\x07\x08\x09\x0a\x0d");

        assert_eq!(data.control_calls.len(), 5);
        assert_eq!(data.control_calls[0], 0x07); // BEL
        assert_eq!(data.control_calls[1], 0x08); // BS
        assert_eq!(data.control_calls[2], 0x09); // HT
        assert_eq!(data.control_calls[3], 0x0a); // LF
        assert_eq!(data.control_calls[4], 0x0d); // CR
    }

    #[test]
    fn test_escape_sequence() {
        let mut vt = VTerm::new(24, 80);
        let mut data = TestCallbackData::new();
        let callbacks = create_test_callbacks();

        vt.parser_set_callbacks(&callbacks, &mut data as *mut _ as *mut std::ffi::c_void);

        // ESC 7 (DECSC - save cursor)
        vt.input_write(b"\x1b7");

        assert_eq!(data.escape_calls.len(), 1);
        assert_eq!(data.escape_calls[0], "7");
    }

    #[test]
    fn test_csi_simple() {
        let mut vt = VTerm::new(24, 80);
        let mut data = TestCallbackData::new();
        let callbacks = create_test_callbacks();

        vt.parser_set_callbacks(&callbacks, &mut data as *mut _ as *mut std::ffi::c_void);

        // CSI H (cursor home)
        vt.input_write(b"\x1b[H");

        assert_eq!(data.csi_calls.len(), 1);
        assert_eq!(data.csi_calls[0].3, 'H');
    }

    #[test]
    fn test_csi_with_args() {
        let mut vt = VTerm::new(24, 80);
        let mut data = TestCallbackData::new();
        let callbacks = create_test_callbacks();

        vt.parser_set_callbacks(&callbacks, &mut data as *mut _ as *mut std::ffi::c_void);

        // CSI 10;20H (cursor position)
        vt.input_write(b"\x1b[10;20H");

        assert_eq!(data.csi_calls.len(), 1);
        let (leader, args, intermed, cmd) = &data.csi_calls[0];
        assert!(leader.is_none());
        assert_eq!(args.len(), 2);
        assert_eq!(args[0], 10);
        assert_eq!(args[1], 20);
        assert!(intermed.is_none());
        assert_eq!(*cmd, 'H');
    }

    #[test]
    fn test_csi_with_leader() {
        let mut vt = VTerm::new(24, 80);
        let mut data = TestCallbackData::new();
        let callbacks = create_test_callbacks();

        vt.parser_set_callbacks(&callbacks, &mut data as *mut _ as *mut std::ffi::c_void);

        // CSI ? 25 h (DECTCEM - show cursor)
        vt.input_write(b"\x1b[?25h");

        assert_eq!(data.csi_calls.len(), 1);
        let (leader, args, _, cmd) = &data.csi_calls[0];
        assert_eq!(leader.as_deref(), Some("?"));
        assert_eq!(args.len(), 1);
        assert_eq!(args[0], 25);
        assert_eq!(*cmd, 'h');
    }

    #[test]
    fn test_osc_sequence() {
        let mut vt = VTerm::new(24, 80);
        let mut data = TestCallbackData::new();
        let callbacks = create_test_callbacks();

        vt.parser_set_callbacks(&callbacks, &mut data as *mut _ as *mut std::ffi::c_void);

        // OSC 0 ; title BEL (set window title)
        vt.input_write(b"\x1b]0;My Title\x07");

        assert_eq!(data.osc_calls.len(), 1);
        let (cmd, text, initial, final_) = &data.osc_calls[0];
        assert_eq!(*cmd, 0);
        assert_eq!(text, "My Title");
        assert!(*initial);
        assert!(*final_);
    }

    #[test]
    fn test_mixed_input() {
        let mut vt = VTerm::new(24, 80);
        let mut data = TestCallbackData::new();
        let callbacks = create_test_callbacks();

        vt.parser_set_callbacks(&callbacks, &mut data as *mut _ as *mut std::ffi::c_void);

        // Text, then CSI, then more text
        vt.input_write(b"Hello\x1b[2JWorld");

        assert_eq!(data.text_calls.len(), 2);
        assert_eq!(data.text_calls[0], "Hello");
        assert_eq!(data.text_calls[1], "World");

        assert_eq!(data.csi_calls.len(), 1);
        assert_eq!(data.csi_calls[0].3, 'J');
    }

    #[test]
    fn test_ffi_input_write() {
        let vt = vterm_input_write(std::ptr::null_mut(), std::ptr::null(), 0);
        assert_eq!(vt, 0);

        let vt_ptr = crate::vterm::vterm_new(24, 80);
        let input = b"Hello";
        let written = vterm_input_write(vt_ptr, input.as_ptr() as *const c_char, input.len());
        assert_eq!(written, 5);

        crate::vterm::vterm_free(vt_ptr);
    }
}
