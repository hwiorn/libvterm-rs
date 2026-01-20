//! Unicode character width and combining character detection
//!
//! Optimized implementation with O(1) lookup for BMP characters using lookup tables.
//! Based on Markus Kuhn's wcwidth implementation, updated for Unicode 15.0.

use std::os::raw::c_int;

// ============================================================================
// Lookup Table Generation (compile-time)
// ============================================================================

/// Width values: 0 = zero-width, 1 = normal, 2 = wide, 255 = control (-1)
/// Using u8 to minimize cache footprint
const WIDTH_CONTROL: u8 = 255;
const WIDTH_ZERO: u8 = 0;
const WIDTH_NORMAL: u8 = 1;
const WIDTH_WIDE: u8 = 2;

/// ASCII width lookup table (0x00-0x7F) - 128 bytes, fits in 2 cache lines
static ASCII_WIDTH: [u8; 128] = {
    let mut table = [WIDTH_NORMAL; 128];

    // NUL has width 0
    table[0] = WIDTH_ZERO;

    // C0 control characters (0x01-0x1F) have width -1
    let mut i = 1;
    while i < 0x20 {
        table[i] = WIDTH_CONTROL;
        i += 1;
    }

    // DEL (0x7F) has width -1
    table[0x7F] = WIDTH_CONTROL;

    table
};

/// BMP combining character bitmap (0x0000-0xFFFF)
/// Each bit represents whether a codepoint is a combining character
/// Total size: 8KB (65536 / 8 = 8192 bytes)
static BMP_COMBINING_BITMAP: [u8; 8192] = {
    let mut bitmap = [0u8; 8192];

    // Macro-like const fn to set a range of bits
    const fn set_range(bitmap: &mut [u8; 8192], start: u32, end: u32) {
        let mut cp = start;
        while cp <= end {
            let byte_idx = (cp / 8) as usize;
            let bit_idx = (cp % 8) as u8;
            bitmap[byte_idx] |= 1 << bit_idx;
            cp += 1;
        }
    }

    // Combining Diacritical Marks
    set_range(&mut bitmap, 0x0300, 0x036F);
    // Cyrillic combining marks
    set_range(&mut bitmap, 0x0483, 0x0489);
    // Hebrew combining marks
    set_range(&mut bitmap, 0x0591, 0x05BD);
    set_range(&mut bitmap, 0x05BF, 0x05BF);
    set_range(&mut bitmap, 0x05C1, 0x05C2);
    set_range(&mut bitmap, 0x05C4, 0x05C5);
    set_range(&mut bitmap, 0x05C7, 0x05C7);
    // Arabic combining marks
    set_range(&mut bitmap, 0x0600, 0x0605);
    set_range(&mut bitmap, 0x0610, 0x061A);
    set_range(&mut bitmap, 0x064B, 0x065F);
    set_range(&mut bitmap, 0x0670, 0x0670);
    set_range(&mut bitmap, 0x06D6, 0x06DC);
    set_range(&mut bitmap, 0x06DF, 0x06E4);
    set_range(&mut bitmap, 0x06E7, 0x06E8);
    set_range(&mut bitmap, 0x06EA, 0x06ED);
    // Syriac
    set_range(&mut bitmap, 0x070F, 0x070F);
    set_range(&mut bitmap, 0x0711, 0x0711);
    set_range(&mut bitmap, 0x0730, 0x074A);
    // Thaana
    set_range(&mut bitmap, 0x07A6, 0x07B0);
    // NKo
    set_range(&mut bitmap, 0x07EB, 0x07F3);
    set_range(&mut bitmap, 0x07FD, 0x07FD);
    // Samaritan
    set_range(&mut bitmap, 0x0816, 0x0819);
    set_range(&mut bitmap, 0x081B, 0x0823);
    set_range(&mut bitmap, 0x0825, 0x0827);
    set_range(&mut bitmap, 0x0829, 0x082D);
    // Mandaic
    set_range(&mut bitmap, 0x0859, 0x085B);
    // Devanagari
    set_range(&mut bitmap, 0x0900, 0x0902);
    set_range(&mut bitmap, 0x093A, 0x093A);
    set_range(&mut bitmap, 0x093C, 0x093C);
    set_range(&mut bitmap, 0x0941, 0x0948);
    set_range(&mut bitmap, 0x094D, 0x094D);
    set_range(&mut bitmap, 0x0951, 0x0957);
    set_range(&mut bitmap, 0x0962, 0x0963);
    // Bengali
    set_range(&mut bitmap, 0x0981, 0x0981);
    set_range(&mut bitmap, 0x09BC, 0x09BC);
    set_range(&mut bitmap, 0x09C1, 0x09C4);
    set_range(&mut bitmap, 0x09CD, 0x09CD);
    set_range(&mut bitmap, 0x09E2, 0x09E3);
    set_range(&mut bitmap, 0x09FE, 0x09FE);
    // Gurmukhi
    set_range(&mut bitmap, 0x0A01, 0x0A02);
    set_range(&mut bitmap, 0x0A3C, 0x0A3C);
    set_range(&mut bitmap, 0x0A41, 0x0A42);
    set_range(&mut bitmap, 0x0A47, 0x0A48);
    set_range(&mut bitmap, 0x0A4B, 0x0A4D);
    set_range(&mut bitmap, 0x0A51, 0x0A51);
    set_range(&mut bitmap, 0x0A70, 0x0A71);
    set_range(&mut bitmap, 0x0A75, 0x0A75);
    // Gujarati
    set_range(&mut bitmap, 0x0A81, 0x0A82);
    set_range(&mut bitmap, 0x0ABC, 0x0ABC);
    set_range(&mut bitmap, 0x0AC1, 0x0AC5);
    set_range(&mut bitmap, 0x0AC7, 0x0AC8);
    set_range(&mut bitmap, 0x0ACD, 0x0ACD);
    set_range(&mut bitmap, 0x0AE2, 0x0AE3);
    // Oriya
    set_range(&mut bitmap, 0x0B01, 0x0B01);
    set_range(&mut bitmap, 0x0B3C, 0x0B3C);
    set_range(&mut bitmap, 0x0B3F, 0x0B3F);
    set_range(&mut bitmap, 0x0B41, 0x0B44);
    set_range(&mut bitmap, 0x0B4D, 0x0B4D);
    set_range(&mut bitmap, 0x0B55, 0x0B56);
    set_range(&mut bitmap, 0x0B62, 0x0B63);
    // Tamil
    set_range(&mut bitmap, 0x0B82, 0x0B82);
    set_range(&mut bitmap, 0x0BC0, 0x0BC0);
    set_range(&mut bitmap, 0x0BCD, 0x0BCD);
    // Telugu
    set_range(&mut bitmap, 0x0C00, 0x0C00);
    set_range(&mut bitmap, 0x0C04, 0x0C04);
    set_range(&mut bitmap, 0x0C3E, 0x0C40);
    set_range(&mut bitmap, 0x0C46, 0x0C48);
    set_range(&mut bitmap, 0x0C4A, 0x0C4D);
    set_range(&mut bitmap, 0x0C55, 0x0C56);
    set_range(&mut bitmap, 0x0C62, 0x0C63);
    // Kannada
    set_range(&mut bitmap, 0x0C81, 0x0C81);
    set_range(&mut bitmap, 0x0CBC, 0x0CBC);
    set_range(&mut bitmap, 0x0CBF, 0x0CBF);
    set_range(&mut bitmap, 0x0CC6, 0x0CC6);
    set_range(&mut bitmap, 0x0CCC, 0x0CCD);
    set_range(&mut bitmap, 0x0CE2, 0x0CE3);
    // Malayalam
    set_range(&mut bitmap, 0x0D00, 0x0D01);
    set_range(&mut bitmap, 0x0D3B, 0x0D3C);
    set_range(&mut bitmap, 0x0D41, 0x0D44);
    set_range(&mut bitmap, 0x0D4D, 0x0D4D);
    set_range(&mut bitmap, 0x0D62, 0x0D63);
    // Sinhala
    set_range(&mut bitmap, 0x0DCA, 0x0DCA);
    set_range(&mut bitmap, 0x0DD2, 0x0DD4);
    set_range(&mut bitmap, 0x0DD6, 0x0DD6);
    // Thai
    set_range(&mut bitmap, 0x0E31, 0x0E31);
    set_range(&mut bitmap, 0x0E34, 0x0E3A);
    set_range(&mut bitmap, 0x0E47, 0x0E4E);
    // Lao
    set_range(&mut bitmap, 0x0EB1, 0x0EB1);
    set_range(&mut bitmap, 0x0EB4, 0x0EBC);
    set_range(&mut bitmap, 0x0EC8, 0x0ECD);
    // Tibetan
    set_range(&mut bitmap, 0x0F18, 0x0F19);
    set_range(&mut bitmap, 0x0F35, 0x0F35);
    set_range(&mut bitmap, 0x0F37, 0x0F37);
    set_range(&mut bitmap, 0x0F39, 0x0F39);
    set_range(&mut bitmap, 0x0F71, 0x0F7E);
    set_range(&mut bitmap, 0x0F80, 0x0F84);
    set_range(&mut bitmap, 0x0F86, 0x0F87);
    set_range(&mut bitmap, 0x0F8D, 0x0F97);
    set_range(&mut bitmap, 0x0F99, 0x0FBC);
    set_range(&mut bitmap, 0x0FC6, 0x0FC6);
    // Myanmar
    set_range(&mut bitmap, 0x102D, 0x1030);
    set_range(&mut bitmap, 0x1032, 0x1037);
    set_range(&mut bitmap, 0x1039, 0x103A);
    set_range(&mut bitmap, 0x103D, 0x103E);
    set_range(&mut bitmap, 0x1058, 0x1059);
    set_range(&mut bitmap, 0x105E, 0x1060);
    set_range(&mut bitmap, 0x1071, 0x1074);
    set_range(&mut bitmap, 0x1082, 0x1082);
    set_range(&mut bitmap, 0x1085, 0x1086);
    set_range(&mut bitmap, 0x108D, 0x108D);
    set_range(&mut bitmap, 0x109D, 0x109D);
    // Hangul Jamo (combining/filler)
    set_range(&mut bitmap, 0x1160, 0x11FF);
    // Ethiopic
    set_range(&mut bitmap, 0x135D, 0x135F);
    // Tagalog
    set_range(&mut bitmap, 0x1712, 0x1714);
    // Hanunoo
    set_range(&mut bitmap, 0x1732, 0x1734);
    // Buhid
    set_range(&mut bitmap, 0x1752, 0x1753);
    // Tagbanwa
    set_range(&mut bitmap, 0x1772, 0x1773);
    // Khmer
    set_range(&mut bitmap, 0x17B4, 0x17B5);
    set_range(&mut bitmap, 0x17B7, 0x17BD);
    set_range(&mut bitmap, 0x17C6, 0x17C6);
    set_range(&mut bitmap, 0x17C9, 0x17D3);
    set_range(&mut bitmap, 0x17DD, 0x17DD);
    // Mongolian
    set_range(&mut bitmap, 0x180B, 0x180D);
    set_range(&mut bitmap, 0x180F, 0x180F);
    set_range(&mut bitmap, 0x1885, 0x1886);
    set_range(&mut bitmap, 0x18A9, 0x18A9);
    // Limbu
    set_range(&mut bitmap, 0x1920, 0x1922);
    set_range(&mut bitmap, 0x1927, 0x1928);
    set_range(&mut bitmap, 0x1932, 0x1932);
    set_range(&mut bitmap, 0x1939, 0x193B);
    // Buginese
    set_range(&mut bitmap, 0x1A17, 0x1A18);
    set_range(&mut bitmap, 0x1A1B, 0x1A1B);
    // Tai Tham
    set_range(&mut bitmap, 0x1A56, 0x1A56);
    set_range(&mut bitmap, 0x1A58, 0x1A5E);
    set_range(&mut bitmap, 0x1A60, 0x1A60);
    set_range(&mut bitmap, 0x1A62, 0x1A62);
    set_range(&mut bitmap, 0x1A65, 0x1A6C);
    set_range(&mut bitmap, 0x1A73, 0x1A7C);
    set_range(&mut bitmap, 0x1A7F, 0x1A7F);
    // Combining Diacritical Marks Extended
    set_range(&mut bitmap, 0x1AB0, 0x1ACE);
    // Balinese
    set_range(&mut bitmap, 0x1B00, 0x1B03);
    set_range(&mut bitmap, 0x1B34, 0x1B34);
    set_range(&mut bitmap, 0x1B36, 0x1B3A);
    set_range(&mut bitmap, 0x1B3C, 0x1B3C);
    set_range(&mut bitmap, 0x1B42, 0x1B42);
    set_range(&mut bitmap, 0x1B6B, 0x1B73);
    // Sundanese
    set_range(&mut bitmap, 0x1B80, 0x1B81);
    set_range(&mut bitmap, 0x1BA2, 0x1BA5);
    set_range(&mut bitmap, 0x1BA8, 0x1BA9);
    set_range(&mut bitmap, 0x1BAB, 0x1BAD);
    // Batak
    set_range(&mut bitmap, 0x1BE6, 0x1BE6);
    set_range(&mut bitmap, 0x1BE8, 0x1BE9);
    set_range(&mut bitmap, 0x1BED, 0x1BED);
    set_range(&mut bitmap, 0x1BEF, 0x1BF1);
    // Lepcha
    set_range(&mut bitmap, 0x1C2C, 0x1C33);
    set_range(&mut bitmap, 0x1C36, 0x1C37);
    // Vedic Extensions
    set_range(&mut bitmap, 0x1CD0, 0x1CD2);
    set_range(&mut bitmap, 0x1CD4, 0x1CE0);
    set_range(&mut bitmap, 0x1CE2, 0x1CE8);
    set_range(&mut bitmap, 0x1CED, 0x1CED);
    set_range(&mut bitmap, 0x1CF4, 0x1CF4);
    set_range(&mut bitmap, 0x1CF8, 0x1CF9);
    // Combining Diacritical Marks Supplement
    set_range(&mut bitmap, 0x1DC0, 0x1DFF);
    // Zero-width characters
    set_range(&mut bitmap, 0x200B, 0x200F);
    set_range(&mut bitmap, 0x202A, 0x202E);
    set_range(&mut bitmap, 0x2060, 0x2064);
    set_range(&mut bitmap, 0x2066, 0x206F);
    // Combining Diacritical Marks for Symbols
    set_range(&mut bitmap, 0x20D0, 0x20F0);
    // CJK combining marks
    set_range(&mut bitmap, 0x302A, 0x302D);
    set_range(&mut bitmap, 0x3099, 0x309A);
    // Combining Half Marks
    set_range(&mut bitmap, 0xA66F, 0xA672);
    set_range(&mut bitmap, 0xA674, 0xA67D);
    // Syloti Nagri
    set_range(&mut bitmap, 0xA802, 0xA802);
    set_range(&mut bitmap, 0xA806, 0xA806);
    set_range(&mut bitmap, 0xA80B, 0xA80B);
    set_range(&mut bitmap, 0xA825, 0xA826);
    set_range(&mut bitmap, 0xA82C, 0xA82C);
    // Saurashtra
    set_range(&mut bitmap, 0xA8C4, 0xA8C5);
    // Combining Devanagari
    set_range(&mut bitmap, 0xA8E0, 0xA8F1);
    set_range(&mut bitmap, 0xA8FF, 0xA8FF);
    // Kayah Li
    set_range(&mut bitmap, 0xA926, 0xA92D);
    // Rejang
    set_range(&mut bitmap, 0xA947, 0xA951);
    // Hangul Jamo Extended-A
    set_range(&mut bitmap, 0xA980, 0xA982);
    set_range(&mut bitmap, 0xA9B3, 0xA9B3);
    set_range(&mut bitmap, 0xA9B6, 0xA9B9);
    set_range(&mut bitmap, 0xA9BC, 0xA9BD);
    // Javanese
    set_range(&mut bitmap, 0xA9E5, 0xA9E5);
    // Myanmar Extended-B
    set_range(&mut bitmap, 0xAA29, 0xAA2E);
    set_range(&mut bitmap, 0xAA31, 0xAA32);
    set_range(&mut bitmap, 0xAA35, 0xAA36);
    set_range(&mut bitmap, 0xAA43, 0xAA43);
    set_range(&mut bitmap, 0xAA4C, 0xAA4C);
    // Tai Viet
    set_range(&mut bitmap, 0xAA7C, 0xAA7C);
    set_range(&mut bitmap, 0xAAB0, 0xAAB0);
    set_range(&mut bitmap, 0xAAB2, 0xAAB4);
    set_range(&mut bitmap, 0xAAB7, 0xAAB8);
    set_range(&mut bitmap, 0xAABE, 0xAABF);
    set_range(&mut bitmap, 0xAAC1, 0xAAC1);
    // Meetei Mayek
    set_range(&mut bitmap, 0xAAEC, 0xAAED);
    set_range(&mut bitmap, 0xAAF6, 0xAAF6);
    // Meetei Mayek Extensions
    set_range(&mut bitmap, 0xABE5, 0xABE5);
    set_range(&mut bitmap, 0xABE8, 0xABE8);
    set_range(&mut bitmap, 0xABED, 0xABED);
    // Hebrew
    set_range(&mut bitmap, 0xFB1E, 0xFB1E);
    // Variation Selectors
    set_range(&mut bitmap, 0xFE00, 0xFE0F);
    // Combining Half Marks
    set_range(&mut bitmap, 0xFE20, 0xFE2F);
    // Zero-width
    set_range(&mut bitmap, 0xFEFF, 0xFEFF);
    // Specials
    set_range(&mut bitmap, 0xFFF9, 0xFFFB);

    bitmap
};

/// BMP wide character bitmap (0x0000-0xFFFF)
/// Each bit represents whether a codepoint is a wide (2-cell) character
/// Total size: 8KB
static BMP_WIDE_BITMAP: [u8; 8192] = {
    let mut bitmap = [0u8; 8192];

    const fn set_range(bitmap: &mut [u8; 8192], start: u32, end: u32) {
        let mut cp = start;
        while cp <= end {
            let byte_idx = (cp / 8) as usize;
            let bit_idx = (cp % 8) as u8;
            bitmap[byte_idx] |= 1 << bit_idx;
            cp += 1;
        }
    }

    // Hangul Jamo
    set_range(&mut bitmap, 0x1100, 0x115F);
    // Miscellaneous symbols
    set_range(&mut bitmap, 0x231A, 0x231B);
    set_range(&mut bitmap, 0x2329, 0x232A);
    set_range(&mut bitmap, 0x23E9, 0x23EC);
    set_range(&mut bitmap, 0x23F0, 0x23F0);
    set_range(&mut bitmap, 0x23F3, 0x23F3);
    set_range(&mut bitmap, 0x25FD, 0x25FE);
    set_range(&mut bitmap, 0x2614, 0x2615);
    set_range(&mut bitmap, 0x2648, 0x2653);
    set_range(&mut bitmap, 0x267F, 0x267F);
    set_range(&mut bitmap, 0x2693, 0x2693);
    set_range(&mut bitmap, 0x26A1, 0x26A1);
    set_range(&mut bitmap, 0x26AA, 0x26AB);
    set_range(&mut bitmap, 0x26BD, 0x26BE);
    set_range(&mut bitmap, 0x26C4, 0x26C5);
    set_range(&mut bitmap, 0x26CE, 0x26CE);
    set_range(&mut bitmap, 0x26D4, 0x26D4);
    set_range(&mut bitmap, 0x26EA, 0x26EA);
    set_range(&mut bitmap, 0x26F2, 0x26F3);
    set_range(&mut bitmap, 0x26F5, 0x26F5);
    set_range(&mut bitmap, 0x26FA, 0x26FA);
    set_range(&mut bitmap, 0x26FD, 0x26FD);
    set_range(&mut bitmap, 0x2702, 0x2702);
    set_range(&mut bitmap, 0x2705, 0x2705);
    set_range(&mut bitmap, 0x2708, 0x270D);
    set_range(&mut bitmap, 0x270F, 0x270F);
    set_range(&mut bitmap, 0x2712, 0x2712);
    set_range(&mut bitmap, 0x2714, 0x2714);
    set_range(&mut bitmap, 0x2716, 0x2716);
    set_range(&mut bitmap, 0x271D, 0x271D);
    set_range(&mut bitmap, 0x2721, 0x2721);
    set_range(&mut bitmap, 0x2728, 0x2728);
    set_range(&mut bitmap, 0x2733, 0x2734);
    set_range(&mut bitmap, 0x2744, 0x2744);
    set_range(&mut bitmap, 0x2747, 0x2747);
    set_range(&mut bitmap, 0x274C, 0x274C);
    set_range(&mut bitmap, 0x274E, 0x274E);
    set_range(&mut bitmap, 0x2753, 0x2755);
    set_range(&mut bitmap, 0x2757, 0x2757);
    set_range(&mut bitmap, 0x2763, 0x2764);
    set_range(&mut bitmap, 0x2795, 0x2797);
    set_range(&mut bitmap, 0x27A1, 0x27A1);
    set_range(&mut bitmap, 0x27B0, 0x27B0);
    set_range(&mut bitmap, 0x27BF, 0x27BF);
    set_range(&mut bitmap, 0x2934, 0x2935);
    set_range(&mut bitmap, 0x2B05, 0x2B07);
    set_range(&mut bitmap, 0x2B1B, 0x2B1C);
    set_range(&mut bitmap, 0x2B50, 0x2B50);
    set_range(&mut bitmap, 0x2B55, 0x2B55);
    // CJK Radicals Supplement
    set_range(&mut bitmap, 0x2E80, 0x2E99);
    set_range(&mut bitmap, 0x2E9B, 0x2EF3);
    // Kangxi Radicals
    set_range(&mut bitmap, 0x2F00, 0x2FD5);
    // Ideographic Description Characters
    set_range(&mut bitmap, 0x2FF0, 0x2FFB);
    // CJK Symbols and Punctuation
    set_range(&mut bitmap, 0x3000, 0x303E);
    // Hiragana
    set_range(&mut bitmap, 0x3041, 0x3096);
    // Katakana
    set_range(&mut bitmap, 0x3099, 0x30FF);
    // Bopomofo
    set_range(&mut bitmap, 0x3105, 0x312F);
    // Hangul Compatibility Jamo
    set_range(&mut bitmap, 0x3131, 0x318E);
    // Kanbun
    set_range(&mut bitmap, 0x3190, 0x31E3);
    // Katakana Phonetic Extensions
    set_range(&mut bitmap, 0x31F0, 0x321E);
    // Enclosed CJK Letters and Months
    set_range(&mut bitmap, 0x3220, 0x3247);
    set_range(&mut bitmap, 0x3250, 0x4DBF);
    // CJK Unified Ideographs
    set_range(&mut bitmap, 0x4E00, 0x9FFF);
    // Yi Syllables
    set_range(&mut bitmap, 0xA000, 0xA48C);
    set_range(&mut bitmap, 0xA490, 0xA4C6);
    // Hangul Jamo Extended-A
    set_range(&mut bitmap, 0xA960, 0xA97C);
    // Hangul Syllables
    set_range(&mut bitmap, 0xAC00, 0xD7A3);
    // CJK Compatibility Ideographs
    set_range(&mut bitmap, 0xF900, 0xFAFF);
    // Vertical Forms
    set_range(&mut bitmap, 0xFE10, 0xFE19);
    // CJK Compatibility Forms
    set_range(&mut bitmap, 0xFE30, 0xFE52);
    set_range(&mut bitmap, 0xFE54, 0xFE66);
    set_range(&mut bitmap, 0xFE68, 0xFE6B);
    // Halfwidth and Fullwidth Forms
    set_range(&mut bitmap, 0xFF01, 0xFF60);
    set_range(&mut bitmap, 0xFFE0, 0xFFE6);

    bitmap
};

// ============================================================================
// SMP (Supplementary Multilingual Plane) Tables for binary search
// ============================================================================

#[derive(Clone, Copy)]
struct Interval {
    first: u32,
    last: u32,
}

impl Interval {
    const fn new(first: u32, last: u32) -> Self {
        Self { first, last }
    }
}

/// SMP combining characters (codepoints >= 0x10000)
/// MUST be sorted by first codepoint for binary search
static SMP_COMBINING: &[Interval] = &[
    // Kharoshthi
    Interval::new(0x10A01, 0x10A03),
    Interval::new(0x10A05, 0x10A06),
    Interval::new(0x10A0C, 0x10A0F),
    Interval::new(0x10A38, 0x10A3A),
    Interval::new(0x10A3F, 0x10A3F),
    // Brahmi
    Interval::new(0x11001, 0x11001),
    Interval::new(0x11038, 0x11046),
    Interval::new(0x1107F, 0x11081),
    Interval::new(0x110B3, 0x110B6),
    Interval::new(0x110B9, 0x110BA),
    // Kaithi
    Interval::new(0x11100, 0x11102),
    Interval::new(0x11127, 0x1112B),
    Interval::new(0x1112D, 0x11134),
    // Chakma
    Interval::new(0x11173, 0x11173),
    Interval::new(0x11180, 0x11181),
    Interval::new(0x111B6, 0x111BE),
    Interval::new(0x111C9, 0x111CC),
    // Sharada
    Interval::new(0x1122F, 0x11231),
    Interval::new(0x11234, 0x11234),
    Interval::new(0x11236, 0x11237),
    Interval::new(0x1123E, 0x1123E),
    // Siddham
    Interval::new(0x112DF, 0x112DF),
    Interval::new(0x112E3, 0x112EA),
    // Grantha
    Interval::new(0x11300, 0x11301),
    Interval::new(0x1133B, 0x1133C),
    Interval::new(0x11340, 0x11340),
    Interval::new(0x11366, 0x1136C),
    Interval::new(0x11370, 0x11374),
    // Newa
    Interval::new(0x11438, 0x1143F),
    Interval::new(0x11442, 0x11444),
    Interval::new(0x11446, 0x11446),
    // Tirhuta
    Interval::new(0x114B3, 0x114B8),
    Interval::new(0x114BA, 0x114BA),
    Interval::new(0x114BF, 0x114C0),
    Interval::new(0x114C2, 0x114C3),
    // Modi
    Interval::new(0x115B2, 0x115B5),
    Interval::new(0x115BC, 0x115BD),
    Interval::new(0x115BF, 0x115C0),
    Interval::new(0x115DC, 0x115DD),
    // Takri
    Interval::new(0x11633, 0x1163A),
    Interval::new(0x1163D, 0x1163D),
    Interval::new(0x1163F, 0x11640),
    // Ahom
    Interval::new(0x116AB, 0x116AB),
    Interval::new(0x116AD, 0x116AD),
    Interval::new(0x116B0, 0x116B5),
    Interval::new(0x116B7, 0x116B7),
    // Bhaiksuki
    Interval::new(0x1171D, 0x1171F),
    Interval::new(0x11722, 0x11725),
    Interval::new(0x11727, 0x1172B),
    // Marchen
    Interval::new(0x11C30, 0x11C36),
    Interval::new(0x11C38, 0x11C3D),
    Interval::new(0x11C3F, 0x11C3F),
    // Masaram Gondi
    Interval::new(0x11C92, 0x11CA7),
    Interval::new(0x11CAA, 0x11CB0),
    Interval::new(0x11CB2, 0x11CB3),
    Interval::new(0x11CB5, 0x11CB6),
    // Musical Symbols
    Interval::new(0x1D167, 0x1D169),
    Interval::new(0x1D173, 0x1D182),
    Interval::new(0x1D185, 0x1D18B),
    Interval::new(0x1D1AA, 0x1D1AD),
    // Ancient Greek Musical Notation
    Interval::new(0x1D242, 0x1D244),
    // Tags (sorted before Variation Selectors)
    Interval::new(0xE0001, 0xE0001),
    Interval::new(0xE0020, 0xE007F),
    // Variation Selectors Supplement
    Interval::new(0xE0100, 0xE01EF),
];

/// SMP wide characters (codepoints >= 0x10000)
static SMP_WIDE: &[Interval] = &[
    // Tangut
    Interval::new(0x16FE0, 0x16FE3),
    Interval::new(0x17000, 0x187F7),
    Interval::new(0x18800, 0x18CD5),
    Interval::new(0x18D00, 0x18D08),
    // Tangut Supplement
    Interval::new(0x1B000, 0x1B11E),
    Interval::new(0x1B150, 0x1B152),
    Interval::new(0x1B164, 0x1B167),
    Interval::new(0x1B170, 0x1B2FB),
    // Emoji
    Interval::new(0x1F004, 0x1F004),
    Interval::new(0x1F0CF, 0x1F0CF),
    Interval::new(0x1F18E, 0x1F18E),
    Interval::new(0x1F191, 0x1F19A),
    Interval::new(0x1F1E6, 0x1F1FF),
    Interval::new(0x1F200, 0x1F202),
    Interval::new(0x1F210, 0x1F23B),
    Interval::new(0x1F240, 0x1F248),
    Interval::new(0x1F250, 0x1F251),
    Interval::new(0x1F260, 0x1F265),
    Interval::new(0x1F300, 0x1F320),
    Interval::new(0x1F32D, 0x1F335),
    Interval::new(0x1F337, 0x1F37C),
    Interval::new(0x1F37E, 0x1F393),
    Interval::new(0x1F3A0, 0x1F3CA),
    Interval::new(0x1F3CF, 0x1F3D3),
    Interval::new(0x1F3E0, 0x1F3F0),
    Interval::new(0x1F3F4, 0x1F3F4),
    Interval::new(0x1F3F8, 0x1F43E),
    Interval::new(0x1F440, 0x1F440),
    Interval::new(0x1F442, 0x1F4FC),
    Interval::new(0x1F4FF, 0x1F53D),
    Interval::new(0x1F54B, 0x1F54E),
    Interval::new(0x1F550, 0x1F567),
    Interval::new(0x1F57A, 0x1F57A),
    Interval::new(0x1F595, 0x1F596),
    Interval::new(0x1F5A4, 0x1F5A4),
    Interval::new(0x1F5FB, 0x1F64F),
    Interval::new(0x1F680, 0x1F6C5),
    Interval::new(0x1F6CC, 0x1F6CC),
    Interval::new(0x1F6D0, 0x1F6D2),
    Interval::new(0x1F6D5, 0x1F6D7),
    Interval::new(0x1F6EB, 0x1F6EC),
    Interval::new(0x1F6F4, 0x1F6FC),
    Interval::new(0x1F7E0, 0x1F7EB),
    Interval::new(0x1F90C, 0x1F93A),
    Interval::new(0x1F93C, 0x1F945),
    Interval::new(0x1F947, 0x1F978),
    Interval::new(0x1F97A, 0x1F9CB),
    Interval::new(0x1F9CD, 0x1F9FF),
    Interval::new(0x1FA70, 0x1FA74),
    Interval::new(0x1FA78, 0x1FA7A),
    Interval::new(0x1FA80, 0x1FA86),
    Interval::new(0x1FA90, 0x1FAA8),
    Interval::new(0x1FAB0, 0x1FAB6),
    Interval::new(0x1FAC0, 0x1FAC2),
    Interval::new(0x1FAD0, 0x1FAD6),
    // CJK Unified Ideographs Extension B-G
    Interval::new(0x20000, 0x2FFFD),
    Interval::new(0x30000, 0x3FFFD),
];

// ============================================================================
// Optimized lookup functions
// ============================================================================

/// Binary search in interval table (for SMP codepoints)
#[inline]
fn bisearch(ucs: u32, table: &[Interval]) -> bool {
    if table.is_empty() {
        return false;
    }

    // Early bounds check
    if ucs < table[0].first || ucs > table[table.len() - 1].last {
        return false;
    }

    let mut lo = 0;
    let mut hi = table.len();

    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if ucs > table[mid].last {
            lo = mid + 1;
        } else if ucs < table[mid].first {
            hi = mid;
        } else {
            return true;
        }
    }

    false
}

/// Check if BMP codepoint is combining (O(1) bitmap lookup)
#[inline(always)]
fn is_bmp_combining(cp: u32) -> bool {
    debug_assert!(cp < 0x10000);
    let byte_idx = (cp / 8) as usize;
    let bit_idx = (cp % 8) as u8;
    (BMP_COMBINING_BITMAP[byte_idx] & (1 << bit_idx)) != 0
}

/// Check if BMP codepoint is wide (O(1) bitmap lookup)
#[inline(always)]
fn is_bmp_wide(cp: u32) -> bool {
    debug_assert!(cp < 0x10000);
    let byte_idx = (cp / 8) as usize;
    let bit_idx = (cp % 8) as u8;
    (BMP_WIDE_BITMAP[byte_idx] & (1 << bit_idx)) != 0
}

/// Get character width with optimized lookup
/// Returns: -1 for control, 0 for combining/zero-width, 1 for normal, 2 for wide
#[inline]
pub fn vterm_unicode_width(codepoint: u32) -> c_int {
    // Fast path: ASCII (0x00-0x7F) - single cache line lookup
    if codepoint < 0x80 {
        let w = ASCII_WIDTH[codepoint as usize];
        return if w == WIDTH_CONTROL { -1 } else { w as c_int };
    }

    // Fast path: C1 control characters (0x80-0x9F)
    if codepoint < 0xA0 {
        return -1;
    }

    // BMP path (0x00A0-0xFFFF) - bitmap lookup O(1)
    if codepoint < 0x10000 {
        // Check combining first (zero width)
        if is_bmp_combining(codepoint) {
            return 0;
        }
        // Check wide
        if is_bmp_wide(codepoint) {
            return 2;
        }
        return 1;
    }

    // SMP path (>= 0x10000) - binary search
    if bisearch(codepoint, SMP_COMBINING) {
        return 0;
    }
    if bisearch(codepoint, SMP_WIDE) {
        return 2;
    }

    1
}

/// Check if character is combining (zero-width)
#[inline]
pub fn vterm_unicode_is_combining(codepoint: u32) -> bool {
    if codepoint < 0x10000 {
        is_bmp_combining(codepoint)
    } else {
        bisearch(codepoint, SMP_COMBINING)
    }
}

// ============================================================================
// FFI Functions
// ============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn vterm_unicode_width_ffi(codepoint: u32) -> c_int {
    vterm_unicode_width(codepoint)
}

#[unsafe(no_mangle)]
pub extern "C" fn vterm_unicode_is_combining_ffi(codepoint: u32) -> c_int {
    if vterm_unicode_is_combining(codepoint) {
        1
    } else {
        0
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ascii_width() {
        assert_eq!(vterm_unicode_width(b'A' as u32), 1);
        assert_eq!(vterm_unicode_width(b'z' as u32), 1);
        assert_eq!(vterm_unicode_width(b' ' as u32), 1);
        assert_eq!(vterm_unicode_width(b'~' as u32), 1);
    }

    #[test]
    fn test_null_width() {
        assert_eq!(vterm_unicode_width(0), 0);
    }

    #[test]
    fn test_control_chars() {
        // C0 controls
        assert_eq!(vterm_unicode_width(0x01), -1);
        assert_eq!(vterm_unicode_width(0x1f), -1);
        assert_eq!(vterm_unicode_width(0x7f), -1); // DEL
                                                   // C1 controls
        assert_eq!(vterm_unicode_width(0x80), -1);
        assert_eq!(vterm_unicode_width(0x9f), -1);
    }

    #[test]
    fn test_combining_chars() {
        // Combining diacritical marks
        assert_eq!(vterm_unicode_width(0x0300), 0); // Combining grave accent
        assert_eq!(vterm_unicode_width(0x0301), 0); // Combining acute accent
        assert_eq!(vterm_unicode_width(0x036F), 0); // End of combining diacriticals
        assert!(vterm_unicode_is_combining(0x0300));
        assert!(vterm_unicode_is_combining(0x0301));

        // Zero-width characters
        assert_eq!(vterm_unicode_width(0x200B), 0); // Zero-width space
        assert_eq!(vterm_unicode_width(0x200C), 0); // ZWNJ
        assert_eq!(vterm_unicode_width(0x200D), 0); // ZWJ
        assert_eq!(vterm_unicode_width(0xFEFF), 0); // BOM/ZWNBSP
    }

    #[test]
    fn test_cjk_width() {
        // CJK Unified Ideographs
        assert_eq!(vterm_unicode_width(0x4E2D), 2); // 中
        assert_eq!(vterm_unicode_width(0x6587), 2); // 文
        assert_eq!(vterm_unicode_width(0x9FFF), 2); // Last CJK

        // Hiragana
        assert_eq!(vterm_unicode_width(0x3042), 2); // あ
        assert_eq!(vterm_unicode_width(0x3096), 2); // Last hiragana

        // Katakana
        assert_eq!(vterm_unicode_width(0x30A2), 2); // ア
        assert_eq!(vterm_unicode_width(0x30FF), 2); // Last katakana

        // Hangul Syllables
        assert_eq!(vterm_unicode_width(0xAC00), 2); // 가
        assert_eq!(vterm_unicode_width(0xD7A3), 2); // Last hangul
    }

    #[test]
    fn test_emoji_width() {
        // Common emoji (fullwidth)
        assert_eq!(vterm_unicode_width(0x1F600), 2); // 😀
        assert_eq!(vterm_unicode_width(0x1F4A9), 2); // 💩
        assert_eq!(vterm_unicode_width(0x1F680), 2); // 🚀
    }

    #[test]
    fn test_fullwidth_forms() {
        // Fullwidth ASCII variants
        assert_eq!(vterm_unicode_width(0xFF01), 2); // ！
        assert_eq!(vterm_unicode_width(0xFF21), 2); // Ａ
        assert_eq!(vterm_unicode_width(0xFF5A), 2); // ｚ
    }

    #[test]
    fn test_non_combining() {
        assert!(!vterm_unicode_is_combining(b'A' as u32));
        assert!(!vterm_unicode_is_combining(0x4E2D)); // 中
        assert!(!vterm_unicode_is_combining(0x1F600)); // 😀
    }

    #[test]
    fn test_smp_combining() {
        // Musical symbols combining marks
        assert!(vterm_unicode_is_combining(0x1D167));
        assert!(vterm_unicode_is_combining(0x1D169));
        assert_eq!(vterm_unicode_width(0x1D167), 0);

        // Variation selectors supplement
        assert!(vterm_unicode_is_combining(0xE0100));
        assert_eq!(vterm_unicode_width(0xE0100), 0);
    }

    #[test]
    fn test_smp_wide() {
        // CJK Extension B
        assert_eq!(vterm_unicode_width(0x20000), 2);
        assert_eq!(vterm_unicode_width(0x2A6DF), 2);

        // CJK Extension C-G
        assert_eq!(vterm_unicode_width(0x30000), 2);
    }

    #[test]
    fn test_latin_extended() {
        // Latin Extended-A
        assert_eq!(vterm_unicode_width(0x0100), 1); // Ā
        assert_eq!(vterm_unicode_width(0x017F), 1); // ſ

        // Latin Extended-B
        assert_eq!(vterm_unicode_width(0x0180), 1);
    }

    #[test]
    fn test_bisearch_edge_cases() {
        // Empty table
        assert!(!bisearch(0x100, &[]));

        // Single element
        let single = [Interval::new(0x100, 0x200)];
        assert!(!bisearch(0x50, &single));
        assert!(bisearch(0x100, &single));
        assert!(bisearch(0x150, &single));
        assert!(bisearch(0x200, &single));
        assert!(!bisearch(0x250, &single));
    }

    #[test]
    fn test_bitmap_boundaries() {
        // Test bitmap boundary conditions
        assert_eq!(vterm_unicode_width(0x00A0), 1); // First non-control after C1
        assert_eq!(vterm_unicode_width(0xFFFF), 1); // Last BMP (not assigned, but should be width 1)
    }

    // Benchmark-style test to verify optimization
    #[test]
    fn test_performance_ascii_path() {
        // ASCII should be extremely fast (single lookup)
        for _ in 0..1000 {
            for c in 0x20u32..0x7F {
                assert_eq!(vterm_unicode_width(c), 1);
            }
        }
    }

    #[test]
    fn test_performance_cjk_path() {
        // CJK should be fast (bitmap lookup)
        for _ in 0..100 {
            for c in 0x4E00u32..0x4F00 {
                assert_eq!(vterm_unicode_width(c), 2);
            }
        }
    }
}
