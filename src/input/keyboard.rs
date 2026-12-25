//! Keyboard input handling

use super::{C1_CSI, C1_SS3, ESC, VTermKey, VTermModifier};
use crate::vterm::VTerm;

#[inline]
fn write_u32_to_buf(buf: &mut [u8], mut n: u32) -> usize {
    if n == 0 {
        buf[0] = b'0';
        return 1;
    }
    
    let mut tmp = [0u8; 10];
    let mut i = 0;
    while n > 0 {
        tmp[i] = b'0' + (n % 10) as u8;
        n /= 10;
        i += 1;
    }
    
    for j in 0..i {
        buf[j] = tmp[i - 1 - j];
    }
    i
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeycodeType {
    None,
    Literal,
    Tab,
    Enter,
    Ss3,
    #[allow(dead_code)]
    Csi,
    CsiCursor,
    CsiNum,
    Keypad,
}

#[derive(Debug, Clone, Copy)]
struct Keycode {
    typ: KeycodeType,
    literal: u8,
    csinum: u8,
}

impl Keycode {
    const fn none() -> Self {
        Self {
            typ: KeycodeType::None,
            literal: 0,
            csinum: 0,
        }
    }

    const fn literal(c: u8) -> Self {
        Self {
            typ: KeycodeType::Literal,
            literal: c,
            csinum: 0,
        }
    }

    const fn tab() -> Self {
        Self {
            typ: KeycodeType::Tab,
            literal: b'\t',
            csinum: 0,
        }
    }

    const fn enter() -> Self {
        Self {
            typ: KeycodeType::Enter,
            literal: b'\r',
            csinum: 0,
        }
    }

    const fn ss3(c: u8) -> Self {
        Self {
            typ: KeycodeType::Ss3,
            literal: c,
            csinum: 0,
        }
    }

    const fn csi_cursor(c: u8) -> Self {
        Self {
            typ: KeycodeType::CsiCursor,
            literal: c,
            csinum: 0,
        }
    }

    const fn csi_num(c: u8, num: u8) -> Self {
        Self {
            typ: KeycodeType::CsiNum,
            literal: c,
            csinum: num,
        }
    }

    const fn keypad(literal: u8, ss3: u8) -> Self {
        Self {
            typ: KeycodeType::Keypad,
            literal,
            csinum: ss3,
        }
    }
}

static KEYCODES: [Keycode; 15] = [
    Keycode::none(),           // NONE
    Keycode::enter(),          // ENTER
    Keycode::tab(),            // TAB
    Keycode::literal(0x7f),    // BACKSPACE == ASCII DEL
    Keycode::literal(0x1b),    // ESCAPE
    Keycode::csi_cursor(b'A'), // UP
    Keycode::csi_cursor(b'B'), // DOWN
    Keycode::csi_cursor(b'D'), // LEFT
    Keycode::csi_cursor(b'C'), // RIGHT
    Keycode::csi_num(b'~', 2), // INS
    Keycode::csi_num(b'~', 3), // DEL
    Keycode::csi_cursor(b'H'), // HOME
    Keycode::csi_cursor(b'F'), // END
    Keycode::csi_num(b'~', 5), // PAGEUP
    Keycode::csi_num(b'~', 6), // PAGEDOWN
];

static KEYCODES_FN: [Keycode; 13] = [
    Keycode::none(),            // F0 - shouldn't happen
    Keycode::ss3(b'P'),         // F1
    Keycode::ss3(b'Q'),         // F2
    Keycode::ss3(b'R'),         // F3
    Keycode::ss3(b'S'),         // F4
    Keycode::csi_num(b'~', 15), // F5
    Keycode::csi_num(b'~', 17), // F6
    Keycode::csi_num(b'~', 18), // F7
    Keycode::csi_num(b'~', 19), // F8
    Keycode::csi_num(b'~', 20), // F9
    Keycode::csi_num(b'~', 21), // F10
    Keycode::csi_num(b'~', 23), // F11
    Keycode::csi_num(b'~', 24), // F12
];

static KEYCODES_KP: [Keycode; 18] = [
    Keycode::keypad(b'0', b'p'),  // KP_0
    Keycode::keypad(b'1', b'q'),  // KP_1
    Keycode::keypad(b'2', b'r'),  // KP_2
    Keycode::keypad(b'3', b's'),  // KP_3
    Keycode::keypad(b'4', b't'),  // KP_4
    Keycode::keypad(b'5', b'u'),  // KP_5
    Keycode::keypad(b'6', b'v'),  // KP_6
    Keycode::keypad(b'7', b'w'),  // KP_7
    Keycode::keypad(b'8', b'x'),  // KP_8
    Keycode::keypad(b'9', b'y'),  // KP_9
    Keycode::keypad(b'*', b'j'),  // KP_MULT
    Keycode::keypad(b'+', b'k'),  // KP_PLUS
    Keycode::keypad(b',', b'l'),  // KP_COMMA
    Keycode::keypad(b'-', b'm'),  // KP_MINUS
    Keycode::keypad(b'.', b'n'),  // KP_PERIOD
    Keycode::keypad(b'/', b'o'),  // KP_DIVIDE
    Keycode::keypad(b'\r', b'M'), // KP_ENTER, as Enter
    Keycode::keypad(b'=', b'X'),  // KP_EQUAL
];

fn fill_utf8(codepoint: u32, buf: &mut [u8]) -> usize {
    if codepoint < 0x80 {
        buf[0] = codepoint as u8;
        1
    } else if codepoint < 0x800 {
        buf[0] = 0xC0 | ((codepoint >> 6) as u8);
        buf[1] = 0x80 | ((codepoint & 0x3F) as u8);
        2
    } else if codepoint < 0x10000 {
        buf[0] = 0xE0 | ((codepoint >> 12) as u8);
        buf[1] = 0x80 | (((codepoint >> 6) & 0x3F) as u8);
        buf[2] = 0x80 | ((codepoint & 0x3F) as u8);
        3
    } else {
        buf[0] = 0xF0 | ((codepoint >> 18) as u8);
        buf[1] = 0x80 | (((codepoint >> 12) & 0x3F) as u8);
        buf[2] = 0x80 | (((codepoint >> 6) & 0x3F) as u8);
        buf[3] = 0x80 | ((codepoint & 0x3F) as u8);
        4
    }
}

impl VTerm {
    pub fn push_output_sprintf_ctrl(&mut self, ctrl: u8, data: &[u8]) {
        if ctrl >= 0x80 && !self.mode.ctrl8bit {
            self.push_output_bytes(&[ESC, ctrl - 0x40]);
        } else {
            self.push_output_bytes(&[ctrl]);
        }
        self.push_output_bytes(data);
    }

    pub fn keyboard_unichar(&mut self, c: u32, mut modifier: VTermModifier) {
        // Shift modifier is never important for Unicode characters apart from Space
        if c != b' ' as u32 {
            modifier &= !VTermModifier::SHIFT;
        }

        if modifier == VTermModifier::NONE {
            let mut buf = [0u8; 6];
            let len = fill_utf8(c, &mut buf);
            self.push_output_bytes(&buf[..len]);
            return;
        }

        let needs_csiu = match c as u8 {
            // Special Ctrl- letters that can't be represented otherwise
            b'i' | b'j' | b'm' | b'[' => true,
            // Ctrl-\ ] ^ _ don't need CSIu
            b'\\' | b']' | b'^' | b'_' => false,
            // Shift-space needs CSIu
            b' ' => (modifier & VTermModifier::SHIFT) != VTermModifier::NONE,
            // All other characters need CSIu except for letters a-z
            _ => c < b'a' as u32 || c > b'z' as u32,
        };

        // ALT we can just prefix with ESC; anything else requires CSI u
        if needs_csiu && (modifier & !VTermModifier::ALT) != VTermModifier::NONE {
            let mut buf = [0u8; 16];
            let mut pos = write_u32_to_buf(&mut buf, c);
            buf[pos] = b';';
            pos += 1;
            pos += write_u32_to_buf(&mut buf[pos..], (modifier.0 + 1) as u32);
            buf[pos] = b'u';
            pos += 1;
            self.push_output_sprintf_ctrl(C1_CSI, &buf[..pos]);
            return;
        }

        let mut ch = c;
        if (modifier & VTermModifier::CTRL) != VTermModifier::NONE {
            ch &= 0x1f;
        }

        if (modifier & VTermModifier::ALT) != VTermModifier::NONE {
            self.push_output_bytes(&[ESC, ch as u8]);
        } else {
            self.push_output_bytes(&[ch as u8]);
        }
    }

    pub fn keyboard_key(&mut self, key: VTermKey, modifier: VTermModifier) {
        if key == VTermKey::None {
            return;
        }

        let key_val = key as i32;

        let k = if key_val < VTermKey::FUNCTION_0 {
            if key_val >= KEYCODES.len() as i32 {
                return;
            }
            KEYCODES[key_val as usize]
        } else if (VTermKey::FUNCTION_0..=VTermKey::FUNCTION_MAX).contains(&key_val) {
            let idx = (key_val - VTermKey::FUNCTION_0) as usize;
            if idx >= KEYCODES_FN.len() {
                return;
            }
            KEYCODES_FN[idx]
        } else if key_val >= VTermKey::KP_0 {
            let idx = (key_val - VTermKey::KP_0) as usize;
            if idx >= KEYCODES_KP.len() {
                return;
            }
            KEYCODES_KP[idx]
        } else {
            return;
        };

        self.handle_keycode(k, modifier);
    }

    fn handle_keycode(&mut self, mut k: Keycode, modifier: VTermModifier) {
        match k.typ {
            KeycodeType::None => {}

            KeycodeType::Tab => {
                // Shift-Tab is CSI Z but plain Tab is 0x09
                if modifier == VTermModifier::SHIFT {
                    self.push_output_sprintf_ctrl(C1_CSI, b"Z");
                } else if (modifier & VTermModifier::SHIFT) != VTermModifier::NONE {
                    let mut buf = [0u8; 8];
                    buf[0] = b'1';
                    buf[1] = b';';
                    let pos = 2 + write_u32_to_buf(&mut buf[2..], (modifier.0 + 1) as u32);
                    buf[pos] = b'Z';
                    self.push_output_sprintf_ctrl(C1_CSI, &buf[..pos + 1]);
                } else {
                    self.handle_keycode_literal(k, modifier);
                }
            }

            KeycodeType::Enter => {
                // Enter is CRLF in newline mode, but just LF in linefeed
                if let Some(state) = &self.state
                    && state.mode.newline
                {
                    self.push_output_bytes(b"\r\n");
                    return;
                }
                self.handle_keycode_literal(k, modifier);
            }

            KeycodeType::Literal => {
                self.handle_keycode_literal(k, modifier);
            }

            KeycodeType::Ss3 => {
                if modifier == VTermModifier::NONE {
                    self.push_output_sprintf_ctrl(C1_SS3, &[k.literal]);
                } else {
                    self.handle_keycode_csi(k, modifier);
                }
            }

            KeycodeType::Csi => {
                self.handle_keycode_csi(k, modifier);
            }

            KeycodeType::CsiNum => {
                if modifier == VTermModifier::NONE {
                    let mut buf = [0u8; 8];
                    let pos = write_u32_to_buf(&mut buf, k.csinum as u32);
                    buf[pos] = k.literal;
                    self.push_output_sprintf_ctrl(C1_CSI, &buf[..pos + 1]);
                } else {
                    let mut buf = [0u8; 16];
                    let mut pos = write_u32_to_buf(&mut buf, k.csinum as u32);
                    buf[pos] = b';';
                    pos += 1;
                    pos += write_u32_to_buf(&mut buf[pos..], (modifier.0 + 1) as u32);
                    buf[pos] = k.literal;
                    self.push_output_sprintf_ctrl(C1_CSI, &buf[..pos + 1]);
                }
            }

            KeycodeType::CsiCursor => {
                let cursor_mode = self.state.as_ref().is_some_and(|s| s.mode.cursor);
                if cursor_mode {
                    // SS3 mode
                    if modifier == VTermModifier::NONE {
                        self.push_output_sprintf_ctrl(C1_SS3, &[k.literal]);
                    } else {
                        self.handle_keycode_csi(k, modifier);
                    }
                } else {
                    self.handle_keycode_csi(k, modifier);
                }
            }

            KeycodeType::Keypad => {
                let keypad_mode = self.state.as_ref().is_some_and(|s| s.mode.keypad);
                if keypad_mode {
                    k.literal = k.csinum;
                    if modifier == VTermModifier::NONE {
                        self.push_output_sprintf_ctrl(C1_SS3, &[k.literal]);
                    } else {
                        self.handle_keycode_csi(k, modifier);
                    }
                } else {
                    self.handle_keycode_literal(k, modifier);
                }
            }
        }
    }

    fn handle_keycode_literal(&mut self, k: Keycode, modifier: VTermModifier) {
        if (modifier & (VTermModifier::SHIFT | VTermModifier::CTRL)) != VTermModifier::NONE {
            let mut buf = [0u8; 12];
            let mut pos = write_u32_to_buf(&mut buf, k.literal as u32);
            buf[pos] = b';';
            pos += 1;
            pos += write_u32_to_buf(&mut buf[pos..], (modifier.0 + 1) as u32);
            buf[pos] = b'u';
            self.push_output_sprintf_ctrl(C1_CSI, &buf[..pos + 1]);
        } else if (modifier & VTermModifier::ALT) != VTermModifier::NONE {
            self.push_output_bytes(&[ESC, k.literal]);
        } else {
            self.push_output_bytes(&[k.literal]);
        }
    }

    fn handle_keycode_csi(&mut self, k: Keycode, modifier: VTermModifier) {
        if modifier == VTermModifier::NONE {
            self.push_output_sprintf_ctrl(C1_CSI, &[k.literal]);
        } else {
            let mut buf = [0u8; 8];
            buf[0] = b'1';
            buf[1] = b';';
            let pos = 2 + write_u32_to_buf(&mut buf[2..], (modifier.0 + 1) as u32);
            buf[pos] = k.literal;
            self.push_output_sprintf_ctrl(C1_CSI, &buf[..pos + 1]);
        }
    }

    pub fn keyboard_start_paste(&mut self) {
        if let Some(state) = &self.state
            && state.mode.bracketpaste
        {
            self.push_output_sprintf_ctrl(C1_CSI, b"200~");
        }
    }

    pub fn keyboard_end_paste(&mut self) {
        if let Some(state) = &self.state
            && state.mode.bracketpaste
        {
            self.push_output_sprintf_ctrl(C1_CSI, b"201~");
        }
    }
}

// ============================================================================
// FFI Functions
// ============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn vterm_keyboard_unichar(vt: *mut VTerm, c: u32, modifier: VTermModifier) {
    if vt.is_null() {
        return;
    }
    unsafe {
        (*vt).keyboard_unichar(c, modifier);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn vterm_keyboard_key(vt: *mut VTerm, key: VTermKey, modifier: VTermModifier) {
    if vt.is_null() {
        return;
    }
    unsafe {
        (*vt).keyboard_key(key, modifier);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn vterm_keyboard_start_paste(vt: *mut VTerm) {
    if vt.is_null() {
        return;
    }
    unsafe {
        (*vt).keyboard_start_paste();
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn vterm_keyboard_end_paste(vt: *mut VTerm) {
    if vt.is_null() {
        return;
    }
    unsafe {
        (*vt).keyboard_end_paste();
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_fill_utf8_ascii() {
        let mut buf = [0u8; 6];
        let len = fill_utf8(b'A' as u32, &mut buf);
        assert_eq!(len, 1);
        assert_eq!(buf[0], b'A');
    }

    #[test]
    fn test_fill_utf8_2byte() {
        let mut buf = [0u8; 6];
        let len = fill_utf8(0x00E9, &mut buf); // é
        assert_eq!(len, 2);
        assert_eq!(&buf[..2], &[0xC3, 0xA9]);
    }

    #[test]
    fn test_fill_utf8_3byte() {
        let mut buf = [0u8; 6];
        let len = fill_utf8(0x4E2D, &mut buf); // 中
        assert_eq!(len, 3);
        assert_eq!(&buf[..3], &[0xE4, 0xB8, 0xAD]);
    }

    #[test]
    fn test_fill_utf8_4byte() {
        let mut buf = [0u8; 6];
        let len = fill_utf8(0x1F600, &mut buf); // 😀
        assert_eq!(len, 4);
        assert_eq!(&buf[..4], &[0xF0, 0x9F, 0x98, 0x80]);
    }

    #[test]
    fn test_keyboard_unichar_simple() {
        let mut vt = VTerm::new(24, 80);
        vt.keyboard_unichar(b'A' as u32, VTermModifier::NONE);

        let mut buf = [0u8; 10];
        let len = vt.output_read(&mut buf);
        assert_eq!(len, 1);
        assert_eq!(buf[0], b'A');
    }

    #[test]
    fn test_keyboard_unichar_with_alt() {
        let mut vt = VTerm::new(24, 80);
        vt.keyboard_unichar(b'a' as u32, VTermModifier::ALT);

        let mut buf = [0u8; 10];
        let len = vt.output_read(&mut buf);
        assert_eq!(len, 2);
        assert_eq!(&buf[..2], &[ESC, b'a']);
    }

    #[test]
    fn test_keyboard_unichar_with_ctrl() {
        let mut vt = VTerm::new(24, 80);
        vt.keyboard_unichar(b'c' as u32, VTermModifier::CTRL);

        let mut buf = [0u8; 10];
        let len = vt.output_read(&mut buf);
        assert_eq!(len, 1);
        assert_eq!(buf[0], 0x03); // Ctrl-C
    }

    #[test]
    fn test_keyboard_key_backspace() {
        let mut vt = VTerm::new(24, 80);
        vt.keyboard_key(VTermKey::Backspace, VTermModifier::NONE);

        let mut buf = [0u8; 10];
        let len = vt.output_read(&mut buf);
        assert_eq!(len, 1);
        assert_eq!(buf[0], 0x7f);
    }

    #[test]
    fn test_keyboard_key_escape() {
        let mut vt = VTerm::new(24, 80);
        vt.keyboard_key(VTermKey::Escape, VTermModifier::NONE);

        let mut buf = [0u8; 10];
        let len = vt.output_read(&mut buf);
        assert_eq!(len, 1);
        assert_eq!(buf[0], 0x1b);
    }

    #[test]
    fn test_keyboard_key_arrow_up() {
        let mut vt = VTerm::new(24, 80);
        vt.keyboard_key(VTermKey::Up, VTermModifier::NONE);

        let mut buf = [0u8; 10];
        let len = vt.output_read(&mut buf);
        assert_eq!(len, 3);
        assert_eq!(&buf[..3], &[ESC, b'[', b'A']);
    }

    #[test]
    fn test_keyboard_key_tab() {
        let mut vt = VTerm::new(24, 80);
        vt.keyboard_key(VTermKey::Tab, VTermModifier::NONE);

        let mut buf = [0u8; 10];
        let len = vt.output_read(&mut buf);
        assert_eq!(len, 1);
        assert_eq!(buf[0], b'\t');
    }

    #[test]
    fn test_keyboard_key_shift_tab() {
        let mut vt = VTerm::new(24, 80);
        vt.keyboard_key(VTermKey::Tab, VTermModifier::SHIFT);

        let mut buf = [0u8; 10];
        let len = vt.output_read(&mut buf);
        assert_eq!(len, 3);
        assert_eq!(&buf[..3], &[ESC, b'[', b'Z']);
    }

    #[test]
    fn test_ffi_null_safety() {
        vterm_keyboard_unichar(std::ptr::null_mut(), b'A' as u32, VTermModifier::NONE);
        vterm_keyboard_key(std::ptr::null_mut(), VTermKey::Enter, VTermModifier::NONE);
        vterm_keyboard_start_paste(std::ptr::null_mut());
        vterm_keyboard_end_paste(std::ptr::null_mut());
    }
}
