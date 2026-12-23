//! Bridge between parser layer and state layer
//!
//! This module provides the parser callbacks that forward parsed sequences
//! to the state layer for processing.

#![allow(unsafe_op_in_unsafe_fn)]

use std::os::raw::{c_char, c_int, c_void};

use crate::types::VTermStringFragment;
use crate::vterm::VTermParserCallbacks;

use super::VTermState;

unsafe extern "C" fn on_text(bytes: *const c_char, len: usize, user: *mut c_void) -> c_int {
    if user.is_null() || bytes.is_null() || len == 0 {
        return 0;
    }

    let state = &mut *(user as *mut VTermState);
    let text = std::slice::from_raw_parts(bytes as *const u8, len);

    state.on_text(text) as c_int
}

/// Parser callback: control character
unsafe extern "C" fn on_control(control: u8, user: *mut c_void) -> c_int {
    if user.is_null() {
        return 0;
    }

    let state = &mut *(user as *mut VTermState);
    state.on_control(control) as c_int
}

/// Parser callback: escape sequence
unsafe extern "C" fn on_escape(bytes: *const c_char, len: usize, user: *mut c_void) -> c_int {
    if user.is_null() || bytes.is_null() || len == 0 {
        return 0;
    }

    let state = &mut *(user as *mut VTermState);
    let seq = std::slice::from_raw_parts(bytes as *const u8, len);

    // Handle escape sequences
    match seq[0] {
        b' ' if len == 2 => {
            // S7C1T / S8C1T
            match seq[1] {
                b'F' => {
                    // S7C1T - 7-bit controls
                    if let Some(vt) = state.vt.as_mut() {
                        vt.mode.ctrl8bit = false;
                    }
                    2
                }
                b'G' => {
                    // S8C1T - 8-bit controls
                    if let Some(vt) = state.vt.as_mut() {
                        vt.mode.ctrl8bit = true;
                    }
                    2
                }
                _ => 0,
            }
        }
        b'7' => {
            // DECSC - Save Cursor
            state.savecursor(true);
            1
        }
        b'8' => {
            // DECRC - Restore Cursor
            state.savecursor(false);
            1
        }
        b'=' => {
            // DECKPAM - Keypad Application Mode
            state.mode.keypad = true;
            1
        }
        b'>' => {
            // DECKPNM - Keypad Numeric Mode
            state.mode.keypad = false;
            1
        }
        b'c' => {
            // RIS - Reset to Initial State, which shows the primary screen
            if state.lineinfo_idx != super::BUFIDX_PRIMARY {
                state.settermprop_bool(super::VTermProp::AltScreen, false);
            }
            state.reset(true);
            let full = crate::types::VTermRect {
                start_row: 0,
                end_row: state.rows,
                start_col: 0,
                end_col: state.cols,
            };
            state.erase(full, false);
            1
        }
        b'n' => {
            // LS2 - Locking Shift 2
            state.gl_set = 2;
            1
        }
        b'o' => {
            // LS3 - Locking Shift 3
            state.gl_set = 3;
            1
        }
        b'~' => {
            // LS1R - Locking Shift 1 Right
            state.gr_set = 1;
            1
        }
        b'}' => {
            // LS2R - Locking Shift 2 Right
            state.gr_set = 2;
            1
        }
        b'|' => {
            // LS3R - Locking Shift 3 Right
            state.gr_set = 3;
            1
        }
        b'(' | b')' | b'*' | b'+' if len == 2 => {
            let slot = match seq[0] {
                b'(' => 0,
                b')' => 1,
                b'*' => 2,
                _ => 3,
            };
            state.g_is_dec_graphics[slot] = seq[1] == b'0';
            2
        }
        b'#' if len == 2 => {
            match seq[1] {
                b'3' => {
                    // DECDHL top
                    if !state.mode.leftrightmargin {
                        state.set_lineinfo(state.pos.row, false, 1, 1);
                    }
                    2
                }
                b'4' => {
                    // DECDHL bottom
                    if !state.mode.leftrightmargin {
                        state.set_lineinfo(state.pos.row, false, 1, 2);
                    }
                    2
                }
                b'5' => {
                    // DECSWL
                    if !state.mode.leftrightmargin {
                        state.set_lineinfo(state.pos.row, false, 0, 0);
                    }
                    2
                }
                b'6' => {
                    // DECDWL
                    if !state.mode.leftrightmargin {
                        state.set_lineinfo(state.pos.row, false, 1, 0);
                    }
                    2
                }
                b'8' => {
                    // DECALN - Fill screen with E's
                    let e_char = [b'E' as u32, 0];
                    for row in 0..state.rows {
                        let row_width = state.row_width(row);
                        for col in 0..row_width {
                            let pos = crate::types::VTermPos { row, col };
                            state.putglyph_with_link(&e_char, 1, pos, super::VTermGlyphLink::None);
                        }
                    }
                    2
                }
                _ => 0,
            }
        }
        _ => 0,
    }
}

/// Parser callback: CSI sequence
unsafe extern "C" fn on_csi(
    leader: *const c_char,
    args: *const i64,
    argcount: c_int,
    intermed: *const c_char,
    command: c_char,
    user: *mut c_void,
) -> c_int {
    if user.is_null() {
        return 0;
    }

    let state = &mut *(user as *mut VTermState);

    // Convert leader to slice
    let leader_slice = if leader.is_null() {
        &[]
    } else {
        let mut len = 0;
        while *leader.add(len) != 0 {
            len += 1;
        }
        std::slice::from_raw_parts(leader as *const u8, len)
    };

    // Convert args to slice
    let args_slice = if args.is_null() || argcount <= 0 {
        &[]
    } else {
        std::slice::from_raw_parts(args, argcount as usize)
    };

    // Convert intermed to slice
    let intermed_slice = if intermed.is_null() {
        &[]
    } else {
        let mut len = 0;
        while *intermed.add(len) != 0 {
            len += 1;
        }
        std::slice::from_raw_parts(intermed as *const u8, len)
    };

    state.on_csi(
        leader_slice,
        args_slice,
        argcount,
        intermed_slice,
        command as u8,
    ) as c_int
}

unsafe extern "C" fn on_osc(command: c_int, frag: VTermStringFragment, user: *mut c_void) -> c_int {
    if user.is_null() {
        return 0;
    }

    let state = &mut *(user as *mut VTermState);

    let data = if frag.str_.is_null() || frag.len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(frag.str_ as *const u8, frag.len)
    };

    state.on_osc(command, data, frag.final_) as c_int
}

/// Parser callback: DCS sequence
unsafe extern "C" fn on_dcs(
    command: *const c_char,
    commandlen: usize,
    frag: VTermStringFragment,
    user: *mut c_void,
) -> c_int {
    if user.is_null() {
        return 0;
    }

    let state = &mut *(user as *mut VTermState);

    if commandlen == 0 {
        return 1;
    }

    let cmd_byte = *command as u8;

    let data = if frag.str_.is_null() || frag.len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(frag.str_ as *const u8, frag.len)
    };

    if commandlen == 2 && std::slice::from_raw_parts(command as *const u8, 2) == b"$q" {
        state.on_request_setting(data, frag.initial, frag.final_);
        return 1;
    }

    match cmd_byte {
        b'q' => state.graphics.handle_sixel(data) as c_int,
        b'G' => state.graphics.handle_kitty(data) as c_int,
        _ => 1,
    }
}

/// Parser callback: APC sequence
unsafe extern "C" fn on_apc(_frag: VTermStringFragment, user: *mut c_void) -> c_int {
    if user.is_null() {
        return 0;
    }

    // APC sequences are typically ignored
    1
}

/// Parser callback: PM sequence
unsafe extern "C" fn on_pm(_frag: VTermStringFragment, user: *mut c_void) -> c_int {
    if user.is_null() {
        return 0;
    }

    // PM sequences are typically ignored
    1
}

/// Parser callback: SOS sequence
unsafe extern "C" fn on_sos(_frag: VTermStringFragment, user: *mut c_void) -> c_int {
    if user.is_null() {
        return 0;
    }

    // SOS sequences are typically ignored
    1
}

/// Parser callback: resize
unsafe extern "C" fn on_resize(rows: c_int, cols: c_int, user: *mut c_void) -> c_int {
    if user.is_null() {
        return 0;
    }

    let state = &mut *(user as *mut VTermState);

    let old_rows = state.rows;
    let old_cols = state.cols;
    let old_pos = state.pos;

    // Update state dimensions
    state.rows = rows;
    state.cols = cols;

    // Update scroll region bounds if they covered the full screen or exceed new size
    if state.scrollregion_bottom == old_rows || state.scrollregion_bottom > rows {
        state.scrollregion_bottom = rows;
    }
    if state.scrollregion_top >= state.scrollregion_bottom {
        state.scrollregion_top = 0;
    }
    if state.scrollregion_right == old_cols || state.scrollregion_right > cols {
        state.scrollregion_right = cols;
    }
    if state.scrollregion_left >= state.scrollregion_right {
        state.scrollregion_left = 0;
    }

    // Resize tabstops
    let tabstops_len = ((cols + 7) / 8) as usize;
    state.tabstops.resize(tabstops_len, 0);

    // Keep the line information of both sizes until the text is rewrapped.
    for lineinfo in state.lineinfos.iter_mut().flatten() {
        lineinfo.resize(rows.max(old_rows) as usize, super::VTermLineInfo::default());
    }

    let shown = state.lineinfo_idx;
    let primary = shown == super::BUFIDX_PRIMARY;
    let mut fields = super::VTermStateFields {
        pos: if primary { state.pos } else { state.primary_pos },
        lineinfos: std::array::from_fn(|i| {
            state.lineinfos[i]
                .as_mut()
                .map_or(std::ptr::null_mut(), |lines| lines.as_mut_ptr())
        }),
        reflowed: 0,
    };
    if primary && state.at_phantom {
        fields.pos.col = old_cols;
    }
    let old_primary_pos = fields.pos;
    // The rows that leave a screen now are those of the primary one.
    state.lineinfo_idx = super::BUFIDX_PRIMARY;

    // Propagate resize to state callbacks (e.g. VTermScreen::resize_internal)
    if let Some(callbacks) = state.callbacks {
        if let Some(resize_cb) = (*callbacks).resize {
            resize_cb(rows, cols, &mut fields, state.cbdata);
        }
    }
    state.lineinfo_idx = shown;
    if fields.reflowed != 0 {
        if primary {
            state.pos = fields.pos;
            state.at_phantom = state.mode.autowrap && fields.pos.col >= cols;
        } else {
            state.primary_pos = fields.pos;
            // What was saved on the way to the other screen moves along.
            let saved = &mut state.saved[super::BUFIDX_PRIMARY];
            let saved_col = if saved.at_phantom { old_cols } else { saved.pos.col };
            if (saved.pos.row, saved_col) == (old_primary_pos.row, old_primary_pos.col) {
                saved.pos = fields.pos;
                saved.at_phantom = state.mode.autowrap && fields.pos.col >= cols;
            }
        }
    }
    for saved in &mut state.saved {
        saved.pos.row = saved.pos.row.min(rows - 1);
        saved.pos.col = saved.pos.col.min(cols - 1);
        // The cursor stays on the first half of a wide character at the end.
        saved.at_phantom &= saved.pos.col + 2 >= cols;
    }

    for lineinfo in state.lineinfos.iter_mut().flatten() {
        lineinfo.truncate(rows as usize);
    }

    // Clamp cursor position
    if state.pos.row >= rows {
        state.pos.row = rows - 1;
    }
    if state.pos.col >= cols {
        state.pos.col = cols - 1;
    }
    state.update_cursor(&old_pos, false);

    1
}

/// Static parser callbacks for the state layer
pub static STATE_PARSER_CALLBACKS: VTermParserCallbacks = VTermParserCallbacks {
    text: Some(on_text),
    control: Some(on_control),
    escape: Some(on_escape),
    csi: Some(on_csi),
    osc: Some(on_osc),
    dcs: Some(on_dcs),
    apc: Some(on_apc),
    pm: Some(on_pm),
    sos: Some(on_sos),
    resize: Some(on_resize),
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr;

    #[test]
    fn test_on_control_null_safety() {
        unsafe {
            assert_eq!(on_control(0x0d, ptr::null_mut()), 0);
        }
    }

    #[test]
    fn test_on_csi_null_safety() {
        unsafe {
            assert_eq!(
                on_csi(
                    ptr::null(),
                    ptr::null(),
                    0,
                    ptr::null(),
                    b'H' as c_char,
                    ptr::null_mut()
                ),
                0
            );
        }
    }
}
