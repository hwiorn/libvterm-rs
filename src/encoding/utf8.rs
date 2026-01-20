//! UTF-8 encoding/decoding for libvterm-rs
//!
//! Optimized implementation with ASCII fast path and LUT-based byte classification.

#![allow(clippy::manual_range_contains)]
#![allow(clippy::missing_safety_doc)]

use std::os::raw::c_char;

use super::{VTermEncoding, UNICODE_INVALID};

// Byte classification for UTF-8 decoding
// 0 = ASCII printable (0x20-0x7E)
// 1 = C0 control (0x00-0x1F)
// 2 = DEL (0x7F)
// 3 = Continuation byte (0x80-0xBF)
// 4 = 2-byte start (0xC0-0xDF)
// 5 = 3-byte start (0xE0-0xEF)
// 6 = 4-byte start (0xF0-0xF7)
// 7 = 5-byte start (0xF8-0xFB) - invalid UTF-8
// 8 = 6-byte start (0xFC-0xFD) - invalid UTF-8
// 9 = Invalid (0xFE-0xFF)
const CLASS_ASCII: u8 = 0;
const CLASS_C0: u8 = 1;
const CLASS_DEL: u8 = 2;
const CLASS_CONT: u8 = 3;
const CLASS_2BYTE: u8 = 4;
const CLASS_3BYTE: u8 = 5;
const CLASS_4BYTE: u8 = 6;
const CLASS_5BYTE: u8 = 7;
const CLASS_6BYTE: u8 = 8;
const CLASS_INVALID: u8 = 9;

static BYTE_CLASS: [u8; 256] = {
    let mut table = [CLASS_ASCII; 256];
    let mut i = 0;

    // C0 controls (0x00-0x1F)
    while i < 0x20 {
        table[i] = CLASS_C0;
        i += 1;
    }
    // ASCII printable (0x20-0x7E) - already set to CLASS_ASCII
    // DEL (0x7F)
    table[0x7F] = CLASS_DEL;
    // Continuation bytes (0x80-0xBF)
    i = 0x80;
    while i < 0xC0 {
        table[i] = CLASS_CONT;
        i += 1;
    }
    // 2-byte start (0xC0-0xDF)
    i = 0xC0;
    while i < 0xE0 {
        table[i] = CLASS_2BYTE;
        i += 1;
    }
    // 3-byte start (0xE0-0xEF)
    i = 0xE0;
    while i < 0xF0 {
        table[i] = CLASS_3BYTE;
        i += 1;
    }
    // 4-byte start (0xF0-0xF7)
    i = 0xF0;
    while i < 0xF8 {
        table[i] = CLASS_4BYTE;
        i += 1;
    }
    // 5-byte start (0xF8-0xFB) - technically invalid
    i = 0xF8;
    while i < 0xFC {
        table[i] = CLASS_5BYTE;
        i += 1;
    }
    // 6-byte start (0xFC-0xFD) - technically invalid
    table[0xFC] = CLASS_6BYTE;
    table[0xFD] = CLASS_6BYTE;
    // Invalid (0xFE-0xFF)
    table[0xFE] = CLASS_INVALID;
    table[0xFF] = CLASS_INVALID;

    table
};

// Mask for extracting payload bits from start bytes
static START_BYTE_MASK: [u8; 10] = [
    0x7F, // ASCII (not used)
    0x00, // C0 (not used)
    0x00, // DEL (not used)
    0x3F, // Continuation
    0x1F, // 2-byte start
    0x0F, // 3-byte start
    0x07, // 4-byte start
    0x03, // 5-byte start
    0x01, // 6-byte start
    0x00, // Invalid
];

// Number of continuation bytes expected after start byte
static CONT_BYTES: [i32; 10] = [
    0, // ASCII
    0, // C0
    0, // DEL
    0, // Continuation (error if no start)
    1, // 2-byte
    2, // 3-byte
    3, // 4-byte
    4, // 5-byte
    5, // 6-byte
    0, // Invalid
];

// Minimum valid codepoint for each sequence length (for overlong detection)
static MIN_CODEPOINT: [u32; 7] = [
    0,         // 1-byte (ASCII)
    0x0080,    // 2-byte
    0x0800,    // 3-byte
    0x10000,   // 4-byte
    0x200000,  // 5-byte
    0x4000000, // 6-byte
    0,         // unused
];

#[repr(C)]
#[derive(Debug, Clone, Default)]
pub struct UTF8DecoderData {
    pub bytes_remaining: i32,
    pub bytes_total: i32,
    pub this_cp: u32,
}

impl UTF8DecoderData {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn reset(&mut self) {
        self.bytes_remaining = 0;
        self.bytes_total = 0;
        self.this_cp = 0;
    }
}

#[inline]
pub fn init_utf8(data: &mut UTF8DecoderData) {
    data.reset();
}

#[inline(always)]
fn is_valid_codepoint(cp: u32) -> bool {
    // Surrogates (0xD800-0xDFFF) and non-characters (0xFFFE, 0xFFFF) are invalid
    !(cp >= 0xD800 && cp <= 0xDFFF) && cp != 0xFFFE && cp != 0xFFFF
}

#[inline(always)]
fn is_overlong(cp: u32, bytes_total: i32) -> bool {
    if bytes_total >= 2 && bytes_total <= 6 {
        cp < MIN_CODEPOINT[bytes_total as usize - 1]
    } else {
        false
    }
}

/// Decode UTF-8 bytes into Unicode codepoints
/// Optimized with ASCII fast path and LUT-based byte classification
pub fn decode_utf8(
    data: &mut UTF8DecoderData,
    cp: &mut [u32],
    cpi: &mut usize,
    bytes: &[u8],
    pos: &mut usize,
) {
    let len = bytes.len();
    let cp_len = cp.len();

    while *pos < len && *cpi < cp_len {
        let c = bytes[*pos];
        let class = BYTE_CLASS[c as usize];

        match class {
            CLASS_ASCII => {
                // Fast path: process consecutive ASCII bytes
                if data.bytes_remaining > 0 {
                    // Incomplete sequence before ASCII
                    cp[*cpi] = UNICODE_INVALID;
                    *cpi += 1;
                    data.bytes_remaining = 0;
                    if *cpi >= cp_len {
                        return;
                    }
                }

                // Bulk ASCII processing
                let ascii_start = *pos;
                while *pos < len && *cpi < cp_len {
                    let b = bytes[*pos];
                    if b < 0x20 || b >= 0x7F {
                        break;
                    }
                    cp[*cpi] = b as u32;
                    *cpi += 1;
                    *pos += 1;
                }

                // If we didn't process any (shouldn't happen), process one
                if *pos == ascii_start {
                    cp[*cpi] = c as u32;
                    *cpi += 1;
                    *pos += 1;
                }
            }

            CLASS_C0 | CLASS_DEL => {
                // Control characters - stop decoding
                return;
            }

            CLASS_CONT => {
                // Continuation byte
                if data.bytes_remaining == 0 {
                    // Unexpected continuation
                    cp[*cpi] = UNICODE_INVALID;
                    *cpi += 1;
                    *pos += 1;
                    continue;
                }

                data.this_cp = (data.this_cp << 6) | ((c & 0x3F) as u32);
                data.bytes_remaining -= 1;
                *pos += 1;

                if data.bytes_remaining == 0 {
                    // Sequence complete - validate
                    if is_overlong(data.this_cp, data.bytes_total)
                        || !is_valid_codepoint(data.this_cp)
                    {
                        data.this_cp = UNICODE_INVALID;
                    }
                    cp[*cpi] = data.this_cp;
                    *cpi += 1;
                }
            }

            CLASS_2BYTE | CLASS_3BYTE | CLASS_4BYTE | CLASS_5BYTE | CLASS_6BYTE => {
                // Start of multi-byte sequence
                if data.bytes_remaining > 0 {
                    // Incomplete previous sequence
                    cp[*cpi] = UNICODE_INVALID;
                    *cpi += 1;
                    if *cpi >= cp_len {
                        return;
                    }
                }

                data.this_cp = (c & START_BYTE_MASK[class as usize]) as u32;
                data.bytes_total = CONT_BYTES[class as usize] + 1;
                data.bytes_remaining = CONT_BYTES[class as usize];
                *pos += 1;
            }

            CLASS_INVALID => {
                // Invalid byte (0xFE, 0xFF)
                if data.bytes_remaining > 0 {
                    cp[*cpi] = UNICODE_INVALID;
                    *cpi += 1;
                    data.bytes_remaining = 0;
                    if *cpi >= cp_len {
                        return;
                    }
                }
                cp[*cpi] = UNICODE_INVALID;
                *cpi += 1;
                *pos += 1;
            }

            _ => unreachable!(),
        }
    }
}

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
    fn test_ascii_bulk() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 128];
        let mut cpi = 0usize;
        // Long ASCII string to test bulk processing
        let bytes = b"The quick brown fox jumps over the lazy dog. 0123456789!@#$%^&*()";
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, bytes.len());
        assert_eq!(pos, bytes.len());
        for (i, &b) in bytes.iter().enumerate() {
            assert_eq!(cp[i], b as u32);
        }
    }

    #[test]
    fn test_2byte_utf8() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        let bytes = &[0xC3, 0xA9]; // é = U+00E9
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
        let bytes = &[0xE2, 0x82, 0xAC]; // € = U+20AC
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
        let bytes = &[0xF0, 0x9D, 0x84, 0x9E]; // 𝄞 = U+1D11E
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
        let bytes = &[0x41, 0xC3, 0xA9]; // Aé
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
        let bytes = &[0xC3, 0x41]; // Incomplete 2-byte + ASCII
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
        let bytes = &[0xC1, 0x81]; // Overlong encoding of 'A'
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
        let bytes = &[0xED, 0xA0, 0x80]; // U+D800 (surrogate)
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
        let bytes = b"A\n";
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 1);
        assert_eq!(cp[0], 'A' as u32);
        assert_eq!(pos, 1);
    }

    #[test]
    fn test_stop_at_del() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        let bytes = &[0x41, 0x7F];
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 1);
        assert_eq!(cp[0], 'A' as u32);
        assert_eq!(pos, 1);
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
        let bytes = &[0xC2, 0x80, 0xDF, 0xBF]; // U+0080, U+07FF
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
        let bytes = &[0xE0, 0xA0, 0x80, 0xEF, 0xBF, 0xBD]; // U+0800, U+FFFD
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
        let bytes = &[0xF0, 0x90, 0x80, 0x80, 0xF7, 0xBF, 0xBF, 0xBF]; // U+10000, U+1FFFFF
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
        let bytes = &[0xC2, 0x21]; // C2 followed by '!'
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
        let bytes = &[0xC2, 0xC2, 0x90]; // C2 C2 90 - restart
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
        let bytes = &[0xE0, 0x80, 0x80, 0xE0, 0x9F, 0xBF]; // Overlong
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
        let bytes = &[0xF0, 0x80, 0x80, 0x80, 0xF0, 0x8F, 0xBF, 0xBF]; // Overlong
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

        let bytes1 = &[0xC2];
        let mut pos = 0usize;
        decode_utf8(&mut data, &mut cp, &mut cpi, bytes1, &mut pos);
        assert_eq!(cpi, 0);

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

        let bytes1 = &[0xF0];
        let mut pos = 0usize;
        decode_utf8(&mut data, &mut cp, &mut cpi, bytes1, &mut pos);
        assert_eq!(cpi, 0);

        let bytes2 = &[0x90, 0x80, 0x80];
        pos = 0;
        decode_utf8(&mut data, &mut cp, &mut cpi, bytes2, &mut pos);
        assert_eq!(cpi, 1);
        assert_eq!(cp[0], 0x10000);
    }

    #[test]
    fn test_invalid_bytes_fe_ff() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 16];
        let mut cpi = 0usize;
        let bytes = &[0xFE, 0xFF];
        let mut pos = 0usize;

        decode_utf8(&mut data, &mut cp, &mut cpi, bytes, &mut pos);

        assert_eq!(cpi, 2);
        assert_eq!(cp[0], UNICODE_INVALID);
        assert_eq!(cp[1], UNICODE_INVALID);
    }

    #[test]
    fn test_byte_class_table() {
        // Verify byte classification table
        assert_eq!(BYTE_CLASS[0x00], CLASS_C0);
        assert_eq!(BYTE_CLASS[0x1F], CLASS_C0);
        assert_eq!(BYTE_CLASS[0x20], CLASS_ASCII);
        assert_eq!(BYTE_CLASS[0x7E], CLASS_ASCII);
        assert_eq!(BYTE_CLASS[0x7F], CLASS_DEL);
        assert_eq!(BYTE_CLASS[0x80], CLASS_CONT);
        assert_eq!(BYTE_CLASS[0xBF], CLASS_CONT);
        assert_eq!(BYTE_CLASS[0xC0], CLASS_2BYTE);
        assert_eq!(BYTE_CLASS[0xDF], CLASS_2BYTE);
        assert_eq!(BYTE_CLASS[0xE0], CLASS_3BYTE);
        assert_eq!(BYTE_CLASS[0xEF], CLASS_3BYTE);
        assert_eq!(BYTE_CLASS[0xF0], CLASS_4BYTE);
        assert_eq!(BYTE_CLASS[0xF7], CLASS_4BYTE);
        assert_eq!(BYTE_CLASS[0xF8], CLASS_5BYTE);
        assert_eq!(BYTE_CLASS[0xFB], CLASS_5BYTE);
        assert_eq!(BYTE_CLASS[0xFC], CLASS_6BYTE);
        assert_eq!(BYTE_CLASS[0xFD], CLASS_6BYTE);
        assert_eq!(BYTE_CLASS[0xFE], CLASS_INVALID);
        assert_eq!(BYTE_CLASS[0xFF], CLASS_INVALID);
    }

    #[test]
    fn test_performance_ascii() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 1024];
        let bytes: Vec<u8> = (0x20..0x7F).cycle().take(1000).collect();

        for _ in 0..100 {
            let mut cpi = 0usize;
            let mut pos = 0usize;
            decode_utf8(&mut data, &mut cp, &mut cpi, &bytes, &mut pos);
            assert_eq!(cpi, 1000);
            assert_eq!(pos, 1000);
        }
    }

    #[test]
    fn test_performance_mixed() {
        let mut data = UTF8DecoderData::new();
        let mut cp = [0u32; 1024];
        // Mix of ASCII and UTF-8
        let bytes: Vec<u8> = b"Hello \xE4\xB8\x96\xE7\x95\x8C World \xF0\x9F\x98\x80"
            .iter()
            .cycle()
            .take(500)
            .copied()
            .collect();

        for _ in 0..100 {
            let mut cpi = 0usize;
            let mut pos = 0usize;
            decode_utf8(&mut data, &mut cp, &mut cpi, &bytes, &mut pos);
        }
    }
}
