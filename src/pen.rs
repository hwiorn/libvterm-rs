//! Pen attributes and SGR (Select Graphic Rendition) handling

use std::os::raw::c_int;

use crate::color::{
    VTermColor, VTERM_COLOR_DEFAULT_BG, VTERM_COLOR_DEFAULT_FG, VTERM_COLOR_DEFAULT_MASK,
};

/// VTerm attribute types
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VTermAttr {
    Bold = 1,
    Underline = 2,
    Italic = 3,
    Blink = 4,
    Reverse = 5,
    Conceal = 6,
    Strike = 7,
    Font = 8,
    Foreground = 9,
    Background = 10,
    Small = 11,
    Baseline = 12,
    UnderlineColor = 13,
    Overline = 14,
}

/// Number of attributes
pub const VTERM_N_ATTRS: c_int = 15;

/// Value type enumeration
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VTermValueType {
    Bool = 1,
    Int = 2,
    String = 3,
    Color = 4,
}

/// Number of value types
pub const VTERM_N_VALUETYPES: c_int = 5;

/// Underline styles
pub const VTERM_UNDERLINE_OFF: u32 = 0;
pub const VTERM_UNDERLINE_SINGLE: u32 = 1;
pub const VTERM_UNDERLINE_DOUBLE: u32 = 2;
pub const VTERM_UNDERLINE_CURLY: u32 = 3;

/// Baseline styles
pub const VTERM_BASELINE_NORMAL: u32 = 0;
pub const VTERM_BASELINE_RAISE: u32 = 1;
pub const VTERM_BASELINE_LOWER: u32 = 2;

/// RGB color triple (without metadata)
#[derive(Debug, Clone, Copy, Default)]
pub struct VTermRGB {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

impl VTermRGB {
    pub const fn new(red: u8, green: u8, blue: u8) -> Self {
        Self { red, green, blue }
    }
}

/// ANSI color palette (16 colors)
pub static ANSI_COLORS: [VTermRGB; 16] = [
    // Standard colors
    VTermRGB::new(0, 0, 0),       // 0: black
    VTermRGB::new(224, 0, 0),     // 1: red
    VTermRGB::new(0, 224, 0),     // 2: green
    VTermRGB::new(224, 224, 0),   // 3: yellow
    VTermRGB::new(0, 0, 224),     // 4: blue
    VTermRGB::new(224, 0, 224),   // 5: magenta
    VTermRGB::new(0, 224, 224),   // 6: cyan
    VTermRGB::new(224, 224, 224), // 7: white (light grey)
    // High intensity colors
    VTermRGB::new(128, 128, 128), // 8: bright black (dark grey)
    VTermRGB::new(255, 64, 64),   // 9: bright red
    VTermRGB::new(64, 255, 64),   // 10: bright green
    VTermRGB::new(255, 255, 64),  // 11: bright yellow
    VTermRGB::new(64, 64, 255),   // 12: bright blue
    VTermRGB::new(255, 64, 255),  // 13: bright magenta
    VTermRGB::new(64, 255, 255),  // 14: bright cyan
    VTermRGB::new(255, 255, 255), // 15: bright white
];

/// 6-level color ramp for 216-color cube
pub static RAMP6: [u8; 6] = [0x00, 0x33, 0x66, 0x99, 0xCC, 0xFF];

/// 24-level greyscale ramp
pub static RAMP24: [u8; 24] = [
    0x00, 0x0B, 0x16, 0x21, 0x2C, 0x37, 0x42, 0x4D, 0x58, 0x63, 0x6E, 0x79, 0x85, 0x90, 0x9B, 0xA6,
    0xB1, 0xBC, 0xC7, 0xD2, 0xDD, 0xE8, 0xF3, 0xFF,
];

/// Pen state (text attributes)
#[derive(Debug, Clone, Default)]
pub struct VTermPen {
    pub fg: VTermColor,
    pub bg: VTermColor,
    pub bold: bool,
    pub underline: u32,
    pub italic: bool,
    pub blink: bool,
    pub reverse: bool,
    pub conceal: bool,
    pub strike: bool,
    pub overline: bool,
    pub font: u32,
    pub small: bool,
    pub baseline: u32,
    /// `None` if underlines have the color of the text.
    pub underline_color: Option<VTermColor>,
}

impl VTermPen {
    /// The underline color as attribute value: a default color stands for none.
    pub fn underline_color_value(&self) -> VTermColor {
        self.underline_color.unwrap_or_else(|| {
            let mut color = VTermColor::default();
            color.set_default_fg();
            color
        })
    }
}

/// Look up default ANSI color by index
pub fn lookup_default_color_ansi(idx: usize) -> Option<VTermColor> {
    if idx < 16 {
        let rgb = &ANSI_COLORS[idx];
        Some(VTermColor::rgb(rgb.red, rgb.green, rgb.blue))
    } else {
        None
    }
}

#[inline]
pub fn default_ansi_color(idx: u8) -> VTermColor {
    let rgb = &ANSI_COLORS[(idx as usize) & 0x0F];
    VTermColor::rgb(rgb.red, rgb.green, rgb.blue)
}

/// Look up color from 256-color palette
pub fn lookup_color_palette(index: usize, colors: &[VTermColor; 16]) -> Option<VTermColor> {
    if index < 16 {
        Some(colors[index])
    } else if index < 232 {
        // 216-color cube (indices 16-231)
        let idx = index - 16;
        let r = RAMP6[(idx / 36) % 6];
        let g = RAMP6[(idx / 6) % 6];
        let b = RAMP6[idx % 6];
        Some(VTermColor::rgb(r, g, b))
    } else if index < 256 {
        // 24 greyscales (indices 232-255)
        let idx = index - 232;
        let grey = RAMP24[idx];
        Some(VTermColor::rgb(grey, grey, grey))
    } else {
        None
    }
}

/// Get the value type for an attribute
pub fn get_attr_type(attr: VTermAttr) -> VTermValueType {
    match attr {
        VTermAttr::Bold => VTermValueType::Bool,
        VTermAttr::Underline => VTermValueType::Int,
        VTermAttr::Italic => VTermValueType::Bool,
        VTermAttr::Blink => VTermValueType::Bool,
        VTermAttr::Reverse => VTermValueType::Bool,
        VTermAttr::Conceal => VTermValueType::Bool,
        VTermAttr::Strike => VTermValueType::Bool,
        VTermAttr::Overline => VTermValueType::Bool,
        VTermAttr::Font => VTermValueType::Int,
        VTermAttr::Foreground => VTermValueType::Color,
        VTermAttr::Background => VTermValueType::Color,
        VTermAttr::Small => VTermValueType::Bool,
        VTermAttr::Baseline => VTermValueType::Int,
        VTermAttr::UnderlineColor => VTermValueType::Color,
    }
}

/// Initialize default colors for a new pen
pub fn new_pen_colors() -> (VTermColor, VTermColor, [VTermColor; 16]) {
    // 90% grey foreground, black background
    let mut default_fg = VTermColor::rgb(240, 240, 240);
    let mut default_bg = VTermColor::rgb(0, 0, 0);

    // Set default flags
    unsafe {
        default_fg.type_ = (default_fg.type_ & !VTERM_COLOR_DEFAULT_MASK) | VTERM_COLOR_DEFAULT_FG;
        default_bg.type_ = (default_bg.type_ & !VTERM_COLOR_DEFAULT_MASK) | VTERM_COLOR_DEFAULT_BG;
    }

    // Initialize 16-color palette
    let mut colors = [VTermColor::default(); 16];
    for (i, color) in colors.iter_mut().enumerate() {
        if let Some(c) = lookup_default_color_ansi(i) {
            *color = c;
        }
    }

    (default_fg, default_bg, colors)
}

// FFI function
#[unsafe(no_mangle)]
pub extern "C" fn vterm_get_attr_type(attr: VTermAttr) -> VTermValueType {
    get_attr_type(attr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ansi_colors() {
        assert_eq!(ANSI_COLORS[0].red, 0);
        assert_eq!(ANSI_COLORS[0].green, 0);
        assert_eq!(ANSI_COLORS[0].blue, 0);

        assert_eq!(ANSI_COLORS[1].red, 224);
        assert_eq!(ANSI_COLORS[1].green, 0);
        assert_eq!(ANSI_COLORS[1].blue, 0);

        assert_eq!(ANSI_COLORS[15].red, 255);
        assert_eq!(ANSI_COLORS[15].green, 255);
        assert_eq!(ANSI_COLORS[15].blue, 255);
    }

    #[test]
    fn test_lookup_default_color_ansi() {
        let black = lookup_default_color_ansi(0).unwrap();
        assert_eq!(black.get_rgb(), Some((0, 0, 0)));

        let red = lookup_default_color_ansi(1).unwrap();
        assert_eq!(red.get_rgb(), Some((224, 0, 0)));

        assert!(lookup_default_color_ansi(16).is_none());
    }

    #[test]
    fn test_lookup_color_palette_ansi() {
        let colors = [VTermColor::default(); 16];
        // For indices 0-15, returns the palette color
        let result = lookup_color_palette(0, &colors);
        assert!(result.is_some());
    }

    #[test]
    fn test_lookup_color_palette_216cube() {
        let colors = [VTermColor::default(); 16];

        // Index 16 = first color in cube (0,0,0)
        let color = lookup_color_palette(16, &colors).unwrap();
        assert_eq!(color.get_rgb(), Some((0, 0, 0)));

        // Index 231 = last color in cube (255,255,255)
        let color = lookup_color_palette(231, &colors).unwrap();
        assert_eq!(color.get_rgb(), Some((255, 255, 255)));

        // Index 196 = pure red (255,0,0)
        // 196 - 16 = 180 = 5*36 + 0*6 + 0
        let color = lookup_color_palette(196, &colors).unwrap();
        assert_eq!(color.get_rgb(), Some((255, 0, 0)));
    }

    #[test]
    fn test_lookup_color_palette_greyscale() {
        let colors = [VTermColor::default(); 16];

        // Index 232 = first greyscale (0x00)
        let color = lookup_color_palette(232, &colors).unwrap();
        assert_eq!(color.get_rgb(), Some((0, 0, 0)));

        // Index 255 = last greyscale (0xFF)
        let color = lookup_color_palette(255, &colors).unwrap();
        assert_eq!(color.get_rgb(), Some((255, 255, 255)));
    }

    #[test]
    fn test_get_attr_type() {
        assert_eq!(get_attr_type(VTermAttr::Bold), VTermValueType::Bool);
        assert_eq!(get_attr_type(VTermAttr::Underline), VTermValueType::Int);
        assert_eq!(get_attr_type(VTermAttr::Foreground), VTermValueType::Color);
    }

    #[test]
    fn test_new_pen_colors() {
        let (fg, bg, colors) = new_pen_colors();

        assert!(fg.is_default_fg());
        assert!(bg.is_default_bg());
        assert_eq!(colors.len(), 16);
    }

    #[test]
    fn test_vterm_pen_default() {
        let pen = VTermPen::default();
        assert!(!pen.bold);
        assert_eq!(pen.underline, 0);
        assert!(!pen.italic);
    }
}
