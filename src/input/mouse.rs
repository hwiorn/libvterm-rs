//! Mouse input handling

use std::os::raw::c_int;

use super::{VTermModifier, C1_CSI};
use crate::state::MouseProtocol;
use crate::vterm::VTerm;

const MOUSE_WANT_DRAG: c_int = 0x02;
const MOUSE_WANT_MOVE: c_int = 0x04;

#[inline]
fn write_i32_to_buf(buf: &mut [u8], mut n: i32) -> usize {
    if n == 0 {
        buf[0] = b'0';
        return 1;
    }

    let mut tmp = [0u8; 11];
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
    fn output_mouse(
        &mut self,
        protocol: MouseProtocol,
        mut code: c_int,
        pressed: bool,
        modifiers: c_int,
        mut col: c_int,
        mut row: c_int,
    ) {
        let modifiers = modifiers << 2;

        match protocol {
            MouseProtocol::X10 => {
                if col + 0x21 > 0xff {
                    col = 0xff - 0x21;
                }
                if row + 0x21 > 0xff {
                    row = 0xff - 0x21;
                }

                if !pressed {
                    code = 3;
                }

                let data: [u8; 4] = [
                    b'M',
                    ((code | modifiers) + 0x20) as u8,
                    (col + 0x21) as u8,
                    (row + 0x21) as u8,
                ];
                self.push_output_sprintf_ctrl(C1_CSI, &data);
            }

            MouseProtocol::Utf8 => {
                let mut data = [0u8; 19];
                data[0] = b'M';
                let mut len = 1;

                if !pressed {
                    code = 3;
                }

                len += fill_utf8(((code | modifiers) + 0x20) as u32, &mut data[len..]);
                len += fill_utf8((col + 0x21) as u32, &mut data[len..]);
                len += fill_utf8((row + 0x21) as u32, &mut data[len..]);

                self.push_output_sprintf_ctrl(C1_CSI, &data[..len]);
            }

            MouseProtocol::Sgr => {
                let mut data = [0u8; 32];
                data[0] = b'<';
                let mut len = 1;
                len += write_i32_to_buf(&mut data[len..], code | modifiers);
                data[len] = b';';
                len += 1;
                len += write_i32_to_buf(&mut data[len..], col + 1);
                data[len] = b';';
                len += 1;
                len += write_i32_to_buf(&mut data[len..], row + 1);
                data[len] = if pressed { b'M' } else { b'm' };
                len += 1;
                self.push_output_sprintf_ctrl(C1_CSI, &data[..len]);
            }

            MouseProtocol::Rxvt => {
                if !pressed {
                    code = 3;
                }

                let mut data = [0u8; 32];
                let mut len = 0;
                len += write_i32_to_buf(&mut data[len..], code | modifiers);
                data[len] = b';';
                len += 1;
                len += write_i32_to_buf(&mut data[len..], col + 1);
                data[len] = b';';
                len += 1;
                len += write_i32_to_buf(&mut data[len..], row + 1);
                data[len] = b'M';
                len += 1;
                self.push_output_sprintf_ctrl(C1_CSI, &data[..len]);
            }
        }
    }

    pub fn mouse_move(&mut self, row: c_int, col: c_int, modifier: VTermModifier) {
        let Some(state) = &mut self.state else {
            return;
        };

        if col == state.mouse_col && row == state.mouse_row {
            return;
        }

        state.mouse_col = col;
        state.mouse_row = row;

        let should_report = (state.mouse_flags & MOUSE_WANT_DRAG != 0 && state.mouse_buttons != 0)
            || (state.mouse_flags & MOUSE_WANT_MOVE != 0);

        if should_report {
            let button = if state.mouse_buttons & 0x01 != 0 {
                1
            } else if state.mouse_buttons & 0x02 != 0 {
                2
            } else if state.mouse_buttons & 0x04 != 0 {
                3
            } else {
                4
            };

            let protocol = state.mouse_protocol;
            self.output_mouse(protocol, button - 1 + 0x20, true, modifier.0, col, row);
        }
    }

    pub fn mouse_button(&mut self, button: c_int, pressed: bool, modifier: VTermModifier) {
        let Some(state) = &mut self.state else {
            return;
        };

        let old_buttons = state.mouse_buttons;

        if button > 0 && button <= 3 {
            if pressed {
                state.mouse_buttons |= 1 << (button - 1);
            } else {
                state.mouse_buttons &= !(1 << (button - 1));
            }
        }

        // Most of the time we don't get button releases from 4/5
        if state.mouse_buttons == old_buttons && button < 4 {
            return;
        }

        if state.mouse_flags == 0 {
            return;
        }

        let protocol = state.mouse_protocol;
        let col = state.mouse_col;
        let row = state.mouse_row;

        if button < 4 {
            self.output_mouse(protocol, button - 1, pressed, modifier.0, col, row);
        } else if button < 8 {
            self.output_mouse(protocol, button - 4 + 0x40, pressed, modifier.0, col, row);
        }
    }
}

// ============================================================================
// FFI Functions
// ============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn vterm_mouse_move(
    vt: *mut VTerm,
    row: c_int,
    col: c_int,
    modifier: VTermModifier,
) {
    if vt.is_null() {
        return;
    }
    unsafe {
        (*vt).mouse_move(row, col, modifier);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn vterm_mouse_button(
    vt: *mut VTerm,
    button: c_int,
    pressed: bool,
    modifier: VTermModifier,
) {
    if vt.is_null() {
        return;
    }
    unsafe {
        (*vt).mouse_button(button, pressed, modifier);
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ffi_null_safety() {
        vterm_mouse_move(std::ptr::null_mut(), 0, 0, VTermModifier::NONE);
        vterm_mouse_button(std::ptr::null_mut(), 1, true, VTermModifier::NONE);
    }
}
