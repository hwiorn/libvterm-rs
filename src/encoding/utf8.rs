//! UTF-8 encoding/decoding for libvterm-rs

#![allow(clippy::manual_range_contains)]
#![allow(clippy::missing_safety_doc)]

use std::os::raw::c_char;

use super::{UNICODE_INVALID, VTermEncoding};

/// UTF-8 decoder state
#[repr(C)]
#[derive(Debug, Clone, Default)]
pub struct UTF8DecoderData {
    pub bytes_remaining: i32,
    pub bytes_total: i32,
    pub this_cp: u32,
}

impl UTF8DecoderData {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.bytes_remaining = 0;
        self.bytes_total = 0;
        self.this_cp = 0;
    }
}

/// Initialize UTF-8 decoder state
pub fn init_utf8(data: &mut UTF8DecoderData) {
    data.reset();
}

/// Decode UTF-8 bytes into Unicode codepoints
pub fn decode_utf8(
    data: &mut UTF8DecoderData,
    cp: &mut [u32],
    cpi: &mut usize,
    bytes: &[u8],
    pos: &mut usize,
) {
    while *pos < bytes.len() && *cpi < cp.len() {
        let c = bytes[*pos];

        // C0 control - stop decoding
        if c < 0x20 {
            return;
        }

        // ASCII printable (0x20-0x7e)
        if c >= 0x20 && c < 0x7f {
            if data.bytes_remaining > 0 {
                cp[*cpi] = UNICODE_INVALID;
                *cpi += 1;
            }
            cp[*cpi] = c as u32;
            *cpi += 1;
            data.bytes_remaining = 0;
            *pos += 1;
            continue;
        }

        // DEL - stop decoding
        if c == 0x7f {
            return;
        }

        // Continuation byte (0x80-0xbf)
        if c >= 0x80 && c < 0xc0 {
            if data.bytes_remaining == 0 {
                cp[*cpi] = UNICODE_INVALID;
                *cpi += 1;
                *pos += 1;
                continue;
            }

            data.this_cp <<= 6;
            data.this_cp |= (c & 0x3f) as u32;
            data.bytes_remaining -= 1;

            if data.bytes_remaining == 0 {
                // Check for overlong sequences
                let invalid = match data.bytes_total {
                    2 => data.this_cp < 0x0080,
                    3 => data.this_cp < 0x0800,
                    4 => data.this_cp < 0x10000,
                    5 => data.this_cp < 0x200000,
                    6 => data.this_cp < 0x4000000,
                    _ => false,
                };

                if invalid {
                    data.this_cp = UNICODE_INVALID;
                }

                // Check for invalid codepoints (surrogates, FFFE, FFFF)
                if (data.this_cp >= 0xD800 && data.this_cp <= 0xDFFF)
                    || data.this_cp == 0xFFFE
                    || data.this_cp == 0xFFFF
                {
                    data.this_cp = UNICODE_INVALID;
                }

                cp[*cpi] = data.this_cp;
                *cpi += 1;
            }
            *pos += 1;
            continue;
        }

        // 2-byte sequence start (0xc0-0xdf)
        if c >= 0xc0 && c < 0xe0 {
            if data.bytes_remaining > 0 {
                cp[*cpi] = UNICODE_INVALID;
                *cpi += 1;
            }
            data.this_cp = (c & 0x1f) as u32;
            data.bytes_total = 2;
            data.bytes_remaining = 1;
            *pos += 1;
            continue;
        }

        // 3-byte sequence start (0xe0-0xef)
        if c >= 0xe0 && c < 0xf0 {
            if data.bytes_remaining > 0 {
                cp[*cpi] = UNICODE_INVALID;
                *cpi += 1;
            }
            data.this_cp = (c & 0x0f) as u32;
            data.bytes_total = 3;
            data.bytes_remaining = 2;
            *pos += 1;
            continue;
        }

        // 4-byte sequence start (0xf0-0xf7)
        if c >= 0xf0 && c < 0xf8 {
            if data.bytes_remaining > 0 {
                cp[*cpi] = UNICODE_INVALID;
                *cpi += 1;
            }
            data.this_cp = (c & 0x07) as u32;
            data.bytes_total = 4;
            data.bytes_remaining = 3;
            *pos += 1;
            continue;
        }

        // 5-byte sequence start (0xf8-0xfb) - technically invalid UTF-8
        if c >= 0xf8 && c < 0xfc {
            if data.bytes_remaining > 0 {
                cp[*cpi] = UNICODE_INVALID;
                *cpi += 1;
            }
            data.this_cp = (c & 0x03) as u32;
            data.bytes_total = 5;
            data.bytes_remaining = 4;
            *pos += 1;
            continue;
        }

        // 6-byte sequence start (0xfc-0xfd) - technically invalid UTF-8
        if c >= 0xfc && c < 0xfe {
            if data.bytes_remaining > 0 {
                cp[*cpi] = UNICODE_INVALID;
                *cpi += 1;
            }
            data.this_cp = (c & 0x01) as u32;
            data.bytes_total = 6;
            data.bytes_remaining = 5;
            *pos += 1;
            continue;
        }

        // Invalid byte (0xfe, 0xff)
        cp[*cpi] = UNICODE_INVALID;
        *cpi += 1;
        *pos += 1;
    }
}

// FFI functions

/// FFI wrapper for init_utf8
pub unsafe extern "C" fn init_utf8_ffi(_enc: *mut VTermEncoding, data: *mut std::ffi::c_void) {
    unsafe {
        let data = data as *mut UTF8DecoderData;
        if !data.is_null() {
            (*data).reset();
        }
    }
}

/// FFI wrapper for decode_utf8
pub unsafe extern "C" fn decode_utf8_ffi(
    _enc: *mut VTermEncoding,
    data: *mut std::ffi::c_void,
    cp: *mut u32,
    cpi: *mut i32,
    cplen: i32,
    bytes: *const c_char,
    pos: *mut usize,
    bytelen: usize,
) {
    unsafe {
        let data = &mut *(data as *mut UTF8DecoderData);
        let bytes_slice = std::slice::from_raw_parts(bytes as *const u8, bytelen);
        let cp_slice = std::slice::from_raw_parts_mut(cp, cplen as usize);
        let mut cpi_usize = *cpi as usize;

        decode_utf8(data, cp_slice, &mut cpi_usize, bytes_slice, &mut *pos);

        *cpi = cpi_usize as i32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ascii() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        let bytes = b"Hello";
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 5);
        assert_eq!(cp[0], 'H' as u32);
        assert_eq!(cp[1], 'e' as u32);
        assert_eq!(cp[2], 'l' as u32);
        assert_eq!(cp[3], 'l' as u32);
        assert_eq!(cp[4], 'o' as u32);
        assert_eq!(pos, 5);
    }

    #[test]
    fn test_2byte_utf8() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        // "é" = U+00E9 = 0xC3 0xA9
        let bytes = &[0xC3, 0xA9];
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 1);
        assert_eq!(cp[0], 0x00E9);
        assert_eq!(pos, 2);
    }

    #[test]
    fn test_3byte_utf8() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        // "€" = U+20AC = 0xE2 0x82 0xAC
        let bytes = &[0xE2, 0x82, 0xAC];
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 1);
        assert_eq!(cp[0], 0x20AC);
        assert_eq!(pos, 3);
    }

    #[test]
    fn test_4byte_utf8() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        // "𝄞" = U+1D11E = 0xF0 0x9D 0x84 0x9E
        let bytes = &[0xF0, 0x9D, 0x84, 0x9E];
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 1);
        assert_eq!(cp[0], 0x1D11E);
        assert_eq!(pos, 4);
    }

    #[test]
    fn test_mixed_ascii_utf8() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        // "Aé" = 'A' + U+00E9
        let bytes = &[0x41, 0xC3, 0xA9];
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 2);
        assert_eq!(cp[0], 'A' as u32);
        assert_eq!(cp[1], 0x00E9);
        assert_eq!(pos, 3);
    }

    #[test]
    fn test_invalid_continuation_without_start() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        // Continuation byte without start byte
        let bytes = &[0x80];
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 1);
        assert_eq!(cp[0], UNICODE_INVALID);
    }

    #[test]
    fn test_truncated_sequence() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        // Start of 2-byte sequence followed by ASCII
        let bytes = &[0xC3, 0x41]; // Should produce INVALID + 'A'
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 2);
        assert_eq!(cp[0], UNICODE_INVALID);
        assert_eq!(cp[1], 'A' as u32);
    }

    #[test]
    fn test_overlong_2byte() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        // Overlong encoding of 'A' (0x41) as 2 bytes: 0xC1 0x81
        let bytes = &[0xC1, 0x81];
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 1);
        assert_eq!(cp[0], UNICODE_INVALID);
    }

    #[test]
    fn test_surrogate_pair() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        // U+D800 (surrogate) encoded as UTF-8: 0xED 0xA0 0x80
        let bytes = &[0xED, 0xA0, 0x80];
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 1);
        assert_eq!(cp[0], UNICODE_INVALID);
    }

    #[test]
    fn test_stop_at_c0() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        // "A" followed by newline
        let bytes = b"A\n";
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 1);
        assert_eq!(cp[0], 'A' as u32);
        assert_eq!(pos, 1); // Stopped at newline
    }

    #[test]
    fn test_stop_at_del() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        // "A" followed by DEL
        let bytes = &[0x41, 0x7F];
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 1);
        assert_eq!(cp[0], 'A' as u32);
        assert_eq!(pos, 1); // Stopped at DEL
    }

    #[test]
    fn test_init() {
        let mut data = UTF8DecoderData {
            bytes_remaining: 5,
            bytes_total: 3,
            this_cp: 0x1234,
        };

        init_utf8(&mut data);

        assert_eq!(data.bytes_remaining, 0);
        assert_eq!(data.bytes_total, 0);
        assert_eq!(data.this_cp, 0);
    }

    #[test]
    fn test_2byte_boundary() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        // U+0080 = C2 80, U+07FF = DF BF
        let bytes = &[0xC2, 0x80, 0xDF, 0xBF];
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 2);
        assert_eq!(cp[0], 0x0080);
        assert_eq!(cp[1], 0x07FF);
    }

    #[test]
    fn test_3byte_boundary() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        // U+0800 = E0 A0 80, U+FFFD = EF BF BD
        let bytes = &[0xE0, 0xA0, 0x80, 0xEF, 0xBF, 0xBD];
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 2);
        assert_eq!(cp[0], 0x0800);
        assert_eq!(cp[1], 0xFFFD);
    }

    #[test]
    fn test_4byte_boundary() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        // U+10000 = F0 90 80 80, U+1FFFFF = F7 BF BF BF
        let bytes = &[0xF0, 0x90, 0x80, 0x80, 0xF7, 0xBF, 0xBF, 0xBF];
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 2);
        assert_eq!(cp[0], 0x10000);
        assert_eq!(cp[1], 0x1FFFFF);
    }

    #[test]
    fn test_early_termination_2byte() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        // C2 followed by '!' (0x21)
        let bytes = &[0xC2, 0x21];
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 2);
        assert_eq!(cp[0], UNICODE_INVALID);
        assert_eq!(cp[1], 0x21);
    }

    #[test]
    fn test_early_restart() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        // C2 C2 90 - restart in middle of sequence
        let bytes = &[0xC2, 0xC2, 0x90];
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 2);
        assert_eq!(cp[0], UNICODE_INVALID);
        assert_eq!(cp[1], 0x0090);
    }

    #[test]
    fn test_overlong_3byte() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        // Overlong: E0 80 80 (U+0000), E0 9F BF (U+07FF)
        let bytes = &[0xE0, 0x80, 0x80, 0xE0, 0x9F, 0xBF];
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 2);
        assert_eq!(cp[0], UNICODE_INVALID);
        assert_eq!(cp[1], UNICODE_INVALID);
    }

    #[test]
    fn test_overlong_4byte() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        // Overlong: F0 80 80 80 (U+0000), F0 8F BF BF (U+FFFF)
        let bytes = &[0xF0, 0x80, 0x80, 0x80, 0xF0, 0x8F, 0xBF, 0xBF];
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 2);
        assert_eq!(cp[0], UNICODE_INVALID);
        assert_eq!(cp[1], UNICODE_INVALID);
    }

    #[test]
    fn test_split_write_2byte() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;

        // First part: C2
        let bytes1 = &[0xC2];
        let mut pos = 0usize;
        decode_utf8(&mut data, &mut cp, &mut cpi, bytes1, &mut pos);
        assert_eq!(cpi, 0);

        // Second part: A0
        let bytes2 = &[0xA0];
        pos = 0;
        decode_utf8(&mut data, &mut cp, &mut cpi, bytes2, &mut pos);
        assert_eq!(cpi, 1);
        assert_eq!(cp[0], 0x00A0);
    }

    #[test]
    fn test_split_write_4byte() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;

        // First part: F0
        let bytes1 = &[0xF0];
        let mut pos = 0usize;
        decode_utf8(&mut data, &mut cp, &mut cpi, bytes1, &mut pos);
        assert_eq!(cpi, 0);

        // Second part: 90 80 80
        let bytes2 = &[0x90, 0x80, 0x80];
        pos = 0;
        decode_utf8(&mut data, &mut cp, &mut cpi, bytes2, &mut pos);
        assert_eq!(cpi, 1);
        assert_eq!(cp[0], 0x10000);
    }
}
