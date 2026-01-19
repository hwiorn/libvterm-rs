//! UTF-8 encoding tests
//!
//! These tests verify the UTF-8 decoder functionality.
//! Ported from libvterm's 03encoding_utf8.test

use libvterm_rs::{VTermEncoding, VTermEncodingType, vterm_lookup_encoding};
use std::os::raw::c_char;

struct EncodingTestHarness {
    enc: *mut VTermEncoding,
    data: [u8; 16],
}

impl EncodingTestHarness {
    fn new() -> Self {
        let enc = vterm_lookup_encoding(VTermEncodingType::Utf8, b'u' as c_char);
        assert!(!enc.is_null());

        let mut harness = Self {
            enc,
            data: [0u8; 16],
        };

        unsafe {
            if let Some(init) = (*enc).init {
                init(enc, harness.data.as_mut_ptr() as *mut std::ffi::c_void);
            }
        }

        harness
    }

    fn decode(&mut self, bytes: &[u8]) -> Vec<u32> {
        let mut cp = vec![0u32; bytes.len() + 1];
        let mut cpi: i32 = 0;
        let mut pos: usize = 0;

        unsafe {
            if let Some(decode) = (*self.enc).decode {
                decode(
                    self.enc,
                    self.data.as_mut_ptr() as *mut std::ffi::c_void,
                    cp.as_mut_ptr(),
                    &mut cpi,
                    cp.len() as i32,
                    bytes.as_ptr() as *const c_char,
                    &mut pos,
                    bytes.len(),
                );
            }
        }

        cp.truncate(cpi as usize);
        cp
    }
}

#[test]
fn test_encoding_utf8_low() {
    let mut h = EncodingTestHarness::new();
    let result = h.decode(b"123");
    assert_eq!(result, vec![0x31, 0x32, 0x33]);
}

#[test]
fn test_encoding_utf8_2byte() {
    let mut h = EncodingTestHarness::new();
    let result = h.decode(b"\xC2\x80\xDF\xBF");
    assert_eq!(result, vec![0x0080, 0x07FF]);
}

#[test]
fn test_encoding_utf8_3byte() {
    let mut h = EncodingTestHarness::new();
    let result = h.decode(b"\xE0\xA0\x80\xEF\xBF\xBD");
    assert_eq!(result, vec![0x0800, 0xFFFD]);
}

#[test]
fn test_encoding_utf8_4byte() {
    let mut h = EncodingTestHarness::new();
    let result = h.decode(b"\xF0\x90\x80\x80\xF7\xBF\xBF\xBF");
    assert_eq!(result, vec![0x10000, 0x1FFFFF]);
}

#[test]
fn test_encoding_utf8_early_termination_2byte() {
    let mut h = EncodingTestHarness::new();
    let result = h.decode(b"\xC2!");
    assert_eq!(result, vec![0xFFFD, 0x21]);
}

#[test]
fn test_encoding_utf8_early_termination_3byte() {
    let mut h = EncodingTestHarness::new();
    let result = h.decode(b"\xE0!");
    assert_eq!(result, vec![0xFFFD, 0x21]);

    let result2 = h.decode(b"\xE0\xA0!");
    assert_eq!(result2, vec![0xFFFD, 0x21]);
}

#[test]
fn test_encoding_utf8_early_termination_4byte() {
    let mut h = EncodingTestHarness::new();
    let result = h.decode(b"\xF0!");
    assert_eq!(result, vec![0xFFFD, 0x21]);

    let result2 = h.decode(b"\xF0\x90!");
    assert_eq!(result2, vec![0xFFFD, 0x21]);

    let result3 = h.decode(b"\xF0\x90\x80!");
    assert_eq!(result3, vec![0xFFFD, 0x21]);
}

#[test]
fn test_encoding_utf8_early_restart() {
    let mut h = EncodingTestHarness::new();
    let result = h.decode(b"\xC2\xC2\x90");
    assert_eq!(result, vec![0xFFFD, 0x0090]);
}

#[test]
fn test_encoding_utf8_overlong_2byte() {
    let mut h = EncodingTestHarness::new();
    let result = h.decode(b"\xC0\x80\xC1\xBF");
    assert_eq!(result, vec![0xFFFD, 0xFFFD]);
}

#[test]
fn test_encoding_utf8_overlong_3byte() {
    let mut h = EncodingTestHarness::new();
    let result = h.decode(b"\xE0\x80\x80\xE0\x9F\xBF");
    assert_eq!(result, vec![0xFFFD, 0xFFFD]);
}

#[test]
fn test_encoding_utf8_overlong_4byte() {
    let mut h = EncodingTestHarness::new();
    let result = h.decode(b"\xF0\x80\x80\x80\xF0\x8F\xBF\xBF");
    assert_eq!(result, vec![0xFFFD, 0xFFFD]);
}

#[test]
fn test_encoding_utf8_surrogates() {
    let mut h = EncodingTestHarness::new();
    let result = h.decode(b"\xED\xA0\x80\xED\xBF\xBF");
    assert_eq!(result, vec![0xFFFD, 0xFFFD]);
}

#[test]
fn test_encoding_utf8_split_write_2byte() {
    let mut h = EncodingTestHarness::new();
    let result1 = h.decode(b"\xC2");
    assert_eq!(result1, vec![]);

    let result2 = h.decode(b"\xA0");
    assert_eq!(result2, vec![0x00A0]);
}

#[test]
fn test_encoding_utf8_split_write_3byte() {
    let mut h = EncodingTestHarness::new();

    let result1 = h.decode(b"\xE0");
    assert_eq!(result1, vec![]);

    let result2 = h.decode(b"\xA0\x80");
    assert_eq!(result2, vec![0x0800]);

    let result3 = h.decode(b"\xE0\xA0");
    assert_eq!(result3, vec![]);

    let result4 = h.decode(b"\x80");
    assert_eq!(result4, vec![0x0800]);
}

#[test]
fn test_encoding_utf8_split_write_4byte() {
    let mut h = EncodingTestHarness::new();

    let result1 = h.decode(b"\xF0");
    assert_eq!(result1, vec![]);

    let result2 = h.decode(b"\x90\x80\x80");
    assert_eq!(result2, vec![0x10000]);

    let result3 = h.decode(b"\xF0\x90");
    assert_eq!(result3, vec![]);

    let result4 = h.decode(b"\x80\x80");
    assert_eq!(result4, vec![0x10000]);

    let result5 = h.decode(b"\xF0\x90\x80");
    assert_eq!(result5, vec![]);

    let result6 = h.decode(b"\x80");
    assert_eq!(result6, vec![0x10000]);
}
