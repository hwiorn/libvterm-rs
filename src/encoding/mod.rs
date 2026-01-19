//! Character encoding support for libvterm-rs
//!
//! This module provides encoding/decoding for various character sets used in
//! terminal emulation, including UTF-8 and legacy single-byte encodings.

#![allow(clippy::not_unsafe_ptr_arg_deref)]
#![allow(clippy::unnecessary_cast)]

pub mod utf8;

use std::os::raw::c_char;

/// Unicode replacement character for invalid sequences
pub const UNICODE_INVALID: u32 = 0xFFFD;

/// Encoding type enumeration
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VTermEncodingType {
    Utf8 = 0,
    Single94 = 1,
}

/// Encoding initialization function type
pub type EncodingInitFn = fn(data: &mut [u8]);

/// Encoding decode function type
pub type EncodingDecodeFn =
    fn(data: &mut [u8], cp: &mut [u32], cpi: &mut usize, bytes: &[u8], pos: &mut usize);

/// VTerm encoding trait
pub trait VTermEncodingImpl {
    fn init(&self, data: &mut [u8]);
    fn decode(
        &self,
        data: &mut [u8],
        cp: &mut [u32],
        cpi: &mut usize,
        bytes: &[u8],
        pos: &mut usize,
    );
}

/// C-compatible encoding structure
#[repr(C)]
pub struct VTermEncoding {
    pub init: Option<unsafe extern "C" fn(*mut VTermEncoding, *mut std::ffi::c_void)>,
    pub decode: Option<
        unsafe extern "C" fn(
            *mut VTermEncoding,
            *mut std::ffi::c_void,
            *mut u32,
            *mut i32,
            i32,
            *const c_char,
            *mut usize,
            usize,
        ),
    >,
}

/// Static table encoding for single-byte character sets
#[repr(C)]
pub struct StaticTableEncoding {
    pub enc: VTermEncoding,
    pub chars: [u32; 128],
}

// UTF-8 encoding
static mut ENCODING_UTF8: VTermEncoding = VTermEncoding {
    init: Some(utf8::init_utf8_ffi),
    decode: Some(utf8::decode_utf8_ffi),
};

// US-ASCII encoding
static mut ENCODING_USASCII: VTermEncoding = VTermEncoding {
    init: None,
    decode: Some(decode_usascii_ffi),
};

// DEC Drawing character set
static mut ENCODING_DEC_DRAWING: StaticTableEncoding = StaticTableEncoding {
    enc: VTermEncoding {
        init: None,
        decode: Some(decode_table_ffi),
    },
    chars: {
        let mut chars = [0u32; 128];
        chars[0x60] = 0x25C6; // ◆
        chars[0x61] = 0x2592; // ▒
        chars[0x62] = 0x2409; // ␉
        chars[0x63] = 0x240C; // ␌
        chars[0x64] = 0x240D; // ␍
        chars[0x65] = 0x240A; // ␊
        chars[0x66] = 0x00B0; // °
        chars[0x67] = 0x00B1; // ±
        chars[0x68] = 0x2424; // ␤
        chars[0x69] = 0x240B; // ␋
        chars[0x6a] = 0x2518; // ┘
        chars[0x6b] = 0x2510; // ┐
        chars[0x6c] = 0x250C; // ┌
        chars[0x6d] = 0x2514; // └
        chars[0x6e] = 0x253C; // ┼
        chars[0x6f] = 0x23BA; // ⎺
        chars[0x70] = 0x23BB; // ⎻
        chars[0x71] = 0x2500; // ─
        chars[0x72] = 0x23BC; // ⎼
        chars[0x73] = 0x23BD; // ⎽
        chars[0x74] = 0x251C; // ├
        chars[0x75] = 0x2524; // ┤
        chars[0x76] = 0x2534; // ┴
        chars[0x77] = 0x252C; // ┬
        chars[0x78] = 0x2502; // │
        chars[0x79] = 0x2A7D; // ⩽
        chars[0x7a] = 0x2A7E; // ⩾
        chars[0x7b] = 0x03C0; // π
        chars[0x7c] = 0x2260; // ≠
        chars[0x7d] = 0x00A3; // £
        chars[0x7e] = 0x00B7; // ·
        chars
    },
};

// UK character set
static mut ENCODING_UK: StaticTableEncoding = StaticTableEncoding {
    enc: VTermEncoding {
        init: None,
        decode: Some(decode_table_ffi),
    },
    chars: {
        let mut chars = [0u32; 128];
        chars[0x23] = 0x00A3; // £
        chars
    },
};

/// Decode US-ASCII characters
unsafe extern "C" fn decode_usascii_ffi(
    _enc: *mut VTermEncoding,
    _data: *mut std::ffi::c_void,
    cp: *mut u32,
    cpi: *mut i32,
    cplen: i32,
    bytes: *const c_char,
    pos: *mut usize,
    bytelen: usize,
) {
    unsafe {
        let bytes_slice = std::slice::from_raw_parts(bytes as *const u8, bytelen);
        let is_gr = bytes_slice[*pos] & 0x80;

        while *pos < bytelen && (*cpi as i32) < cplen {
            let c = bytes_slice[*pos] ^ is_gr;

            if c < 0x20 || c == 0x7f || c >= 0x80 {
                return;
            }

            *cp.add(*cpi as usize) = c as u32;
            *cpi += 1;
            *pos += 1;
        }
    }
}

/// Decode using a static table
unsafe extern "C" fn decode_table_ffi(
    enc: *mut VTermEncoding,
    _data: *mut std::ffi::c_void,
    cp: *mut u32,
    cpi: *mut i32,
    cplen: i32,
    bytes: *const c_char,
    pos: *mut usize,
    bytelen: usize,
) {
    unsafe {
        let table = enc as *const StaticTableEncoding;
        let bytes_slice = std::slice::from_raw_parts(bytes as *const u8, bytelen);
        let is_gr = bytes_slice[*pos] & 0x80;

        while *pos < bytelen && (*cpi as i32) < cplen {
            let c = bytes_slice[*pos] ^ is_gr;

            if c < 0x20 || c == 0x7f || c >= 0x80 {
                return;
            }

            let mapped = (*table).chars[c as usize];
            if mapped != 0 {
                *cp.add(*cpi as usize) = mapped;
            } else {
                *cp.add(*cpi as usize) = c as u32;
            }
            *cpi += 1;
            *pos += 1;
        }
    }
}

/// Look up an encoding by type and designation character
#[unsafe(no_mangle)]
pub extern "C" fn vterm_lookup_encoding(
    type_: VTermEncodingType,
    designation: c_char,
) -> *mut VTermEncoding {
    let designation = designation as u8 as char;

    match (type_, designation) {
        (VTermEncodingType::Utf8, 'u') => std::ptr::addr_of_mut!(ENCODING_UTF8),
        (VTermEncodingType::Single94, '0') => unsafe {
            std::ptr::addr_of_mut!(ENCODING_DEC_DRAWING.enc)
        },
        (VTermEncodingType::Single94, 'A') => unsafe { std::ptr::addr_of_mut!(ENCODING_UK.enc) },
        (VTermEncodingType::Single94, 'B') => std::ptr::addr_of_mut!(ENCODING_USASCII),
        _ => std::ptr::null_mut(),
    }
}

/// Rust-friendly encoding lookup
pub fn lookup_encoding(
    type_: VTermEncodingType,
    designation: char,
) -> Option<&'static VTermEncoding> {
    let ptr = vterm_lookup_encoding(type_, designation as c_char);
    if ptr.is_null() {
        None
    } else {
        unsafe { Some(&*ptr) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_lookup_utf8() {
        let enc = lookup_encoding(VTermEncodingType::Utf8, 'u');
        assert!(enc.is_some());
        let enc = enc.unwrap();
        assert!(enc.init.is_some());
        assert!(enc.decode.is_some());
    }

    #[test]
    fn test_lookup_usascii() {
        let enc = lookup_encoding(VTermEncodingType::Single94, 'B');
        assert!(enc.is_some());
        let enc = enc.unwrap();
        assert!(enc.init.is_none());
        assert!(enc.decode.is_some());
    }

    #[test]
    fn test_lookup_dec_drawing() {
        let enc = lookup_encoding(VTermEncodingType::Single94, '0');
        assert!(enc.is_some());
    }

    #[test]
    fn test_lookup_uk() {
        let enc = lookup_encoding(VTermEncodingType::Single94, 'A');
        assert!(enc.is_some());
    }

    #[test]
    fn test_lookup_invalid() {
        let enc = lookup_encoding(VTermEncodingType::Single94, 'Z');
        assert!(enc.is_none());
    }

    #[test]
    fn test_ffi_lookup() {
        let enc = vterm_lookup_encoding(VTermEncodingType::Utf8, 'u' as c_char);
        assert!(!enc.is_null());

        let enc = vterm_lookup_encoding(VTermEncodingType::Single94, 'Z' as c_char);
        assert!(enc.is_null());
    }
}
