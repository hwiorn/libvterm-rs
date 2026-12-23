//! Terminal state layer
//!
//! This module implements the VTermState layer which tracks:
//! - Cursor position and movement
//! - Scroll regions
//! - Terminal modes (autowrap, origin, insert, etc.)
//! - Pen attributes (colors, bold, italic, etc.)
//! - Tab stops
//! - Character encoding state

#![allow(clippy::not_unsafe_ptr_arg_deref)]

pub mod handlers;
pub mod parser_bridge;

use std::os::raw::{c_char, c_int, c_void};
use std::ptr;

use smallvec::SmallVec;

use crate::color::{
    VTERM_COLOR_DEFAULT_BG, VTERM_COLOR_DEFAULT_FG, VTERM_COLOR_DEFAULT_MASK, VTermColor,
};
use crate::encoding::{VTermEncoding, VTermEncodingType, vterm_lookup_encoding};
use crate::graphics::GraphicsState;
use crate::pen::{VTermAttr, VTermPen, VTermValueType, lookup_default_color_ansi};
use crate::types::{VTermPos, VTermRect, VTermStringFragment, VTERM_MAX_CHARS_PER_CELL};
use crate::vterm::VTerm;

/// Encoding instance with state data
#[derive(Clone)]
pub struct VTermEncodingInstance {
    pub enc: *mut VTermEncoding,
    pub data: [u8; 16],
}

// ============================================================================
// Constants
// ============================================================================

/// Buffer index for primary screen
pub const BUFIDX_PRIMARY: usize = 0;
/// Buffer index for alternate screen
pub const BUFIDX_ALTSCREEN: usize = 1;

/// Mouse tracking flags
pub const MOUSE_WANT_CLICK: c_int = 0x01;
pub const MOUSE_WANT_DRAG: c_int = 0x02;
pub const MOUSE_WANT_MOVE: c_int = 0x04;

// ============================================================================
// Terminal Properties
// ============================================================================

/// Terminal property types
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VTermProp {
    CursorVisible = 1,
    CursorBlink = 2,
    AltScreen = 3,
    Title = 4,
    IconName = 5,
    Reverse = 6,
    CursorShape = 7,
    Mouse = 8,
    FocusReport = 9,
}

/// Number of properties
pub const VTERM_N_PROPS: c_int = 10;

/// Cursor shapes
pub const VTERM_PROP_CURSORSHAPE_BLOCK: c_int = 1;
pub const VTERM_PROP_CURSORSHAPE_UNDERLINE: c_int = 2;
pub const VTERM_PROP_CURSORSHAPE_BAR_LEFT: c_int = 3;

/// Mouse modes
pub const VTERM_PROP_MOUSE_NONE: c_int = 0;
pub const VTERM_PROP_MOUSE_CLICK: c_int = 1;
pub const VTERM_PROP_MOUSE_DRAG: c_int = 2;
pub const VTERM_PROP_MOUSE_MOVE: c_int = 3;

// ============================================================================
// Selection
// ============================================================================

/// Selection mask flags
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VTermSelectionMask {
    Clipboard = 1 << 0,
    Primary = 1 << 1,
    Secondary = 1 << 2,
    Select = 1 << 3,
    Cut0 = 1 << 4,
}

// ============================================================================
// Value Union (for FFI)
// ============================================================================

/// Union type for passing values across FFI boundary
#[repr(C)]
#[derive(Clone, Copy)]
pub union VTermValue {
    pub boolean: c_int,
    pub number: c_int,
    pub string: VTermStringFragment,
    pub color: VTermColor,
}

impl Default for VTermValue {
    fn default() -> Self {
        VTermValue { boolean: 0 }
    }
}

// ============================================================================
// Glyph and Line Info
// ============================================================================

/// Information about a glyph being output
#[repr(C)]
#[derive(Debug, Clone)]
pub struct VTermGlyphInfo {
    pub chars: *const u32,
    pub width: c_int,
    pub protected_cell: c_int,
    pub dwl: c_int,
    pub dhl: c_int,
    /// Which link the cell gets.
    pub link: VTermGlyphLink,
}

/// Which link the cell of a glyph gets.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum VTermGlyphLink {
    /// That of `vterm_screen_set_link`.
    #[default]
    Current,
    /// The one it has: the glyph only gets another combining character.
    Keep,
    None,
}

impl Default for VTermGlyphInfo {
    fn default() -> Self {
        Self {
            chars: ptr::null(),
            width: 0,
            protected_cell: 0,
            dwl: 0,
            dhl: 0,
            link: VTermGlyphLink::Current,
        }
    }
}

/// Information about a line
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct VTermLineInfo {
    pub doublewidth: u8,
    pub doubleheight: u8,
    pub continuation: u8,
}

/// State fields that can be modified during resize callback
#[repr(C)]
#[derive(Debug, Clone)]
pub struct VTermStateFields {
    pub pos: VTermPos,
    pub lineinfos: [*mut VTermLineInfo; 2],
    /// Set by the callee if `pos` and `lineinfos` are those of rewrapped text. A
    /// column equal to the width then means that the next character wraps.
    pub reflowed: c_int,
}

impl Default for VTermStateFields {
    fn default() -> Self {
        Self {
            pos: VTermPos::default(),
            lineinfos: [ptr::null_mut(), ptr::null_mut()],
            reflowed: 0,
        }
    }
}

// ============================================================================
// Callbacks
// ============================================================================

/// State layer callbacks
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct VTermStateCallbacks {
    pub putglyph: Option<unsafe extern "C" fn(*mut VTermGlyphInfo, VTermPos, *mut c_void) -> c_int>,
    pub movecursor: Option<unsafe extern "C" fn(VTermPos, VTermPos, c_int, *mut c_void) -> c_int>,
    pub scrollrect: Option<unsafe extern "C" fn(VTermRect, c_int, c_int, *mut c_void) -> c_int>,
    pub moverect: Option<unsafe extern "C" fn(VTermRect, VTermRect, *mut c_void) -> c_int>,
    pub erase: Option<unsafe extern "C" fn(VTermRect, c_int, *mut c_void) -> c_int>,
    pub initpen: Option<unsafe extern "C" fn(*mut c_void) -> c_int>,
    pub setpenattr: Option<unsafe extern "C" fn(VTermAttr, *mut VTermValue, *mut c_void) -> c_int>,
    pub settermprop: Option<unsafe extern "C" fn(VTermProp, *mut VTermValue, *mut c_void) -> c_int>,
    pub bell: Option<unsafe extern "C" fn(*mut c_void) -> c_int>,
    pub resize:
        Option<unsafe extern "C" fn(c_int, c_int, *mut VTermStateFields, *mut c_void) -> c_int>,
    pub setlineinfo: Option<
        unsafe extern "C" fn(
            c_int,
            *const VTermLineInfo,
            *const VTermLineInfo,
            *mut c_void,
        ) -> c_int,
    >,
    pub sb_clear: Option<unsafe extern "C" fn(*mut c_void) -> c_int>,
}

/// Fallback callbacks for unrecognized sequences
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct VTermStateFallbacks {
    pub control: Option<unsafe extern "C" fn(u8, *mut c_void) -> c_int>,
    pub csi: Option<
        unsafe extern "C" fn(
            *const c_char,
            *const i64,
            c_int,
            *const c_char,
            c_char,
            *mut c_void,
        ) -> c_int,
    >,
    pub osc: Option<unsafe extern "C" fn(c_int, VTermStringFragment, *mut c_void) -> c_int>,
    pub dcs: Option<
        unsafe extern "C" fn(*const c_char, usize, VTermStringFragment, *mut c_void) -> c_int,
    >,
    pub apc: Option<unsafe extern "C" fn(VTermStringFragment, *mut c_void) -> c_int>,
    pub pm: Option<unsafe extern "C" fn(VTermStringFragment, *mut c_void) -> c_int>,
    pub sos: Option<unsafe extern "C" fn(VTermStringFragment, *mut c_void) -> c_int>,
}

/// Selection callbacks
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct VTermSelectionCallbacks {
    pub set:
        Option<unsafe extern "C" fn(VTermSelectionMask, VTermStringFragment, *mut c_void) -> c_int>,
    pub query: Option<unsafe extern "C" fn(VTermSelectionMask, *mut c_void) -> c_int>,
}

// ============================================================================
// Mouse Protocol
// ============================================================================

/// Mouse encoding protocol
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MouseProtocol {
    #[default]
    X10 = 0,
    Utf8 = 1,
    Sgr = 2,
    Rxvt = 3,
}

// ============================================================================
// Selection State
// ============================================================================

/// Internal selection state
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SelectionState {
    #[default]
    Initial,
    Selected,
    Query,
    SetInitial,
    Set,
    Invalid,
}

// ============================================================================
// Terminal Mode Flags
// ============================================================================

/// Terminal mode flags
#[derive(Debug, Clone, Copy, Default)]
pub struct VTermModeFlags {
    pub keypad: bool,
    pub cursor: bool,
    pub autowrap: bool,
    pub insert: bool,
    pub newline: bool,
    pub cursor_visible: bool,
    pub cursor_blink: bool,
    pub cursor_shape: u8,
    pub alt_screen: bool,
    pub origin: bool,
    pub screen: bool,
    pub leftrightmargin: bool,
    pub bracketpaste: bool,
    pub report_focus: bool,
}

// ============================================================================
// Saved Cursor State
// ============================================================================

/// Saved cursor state (for DECSC/DECRC)
#[derive(Debug, Clone)]
pub struct SavedState {
    pub pos: VTermPos,
    /// Whether the next character wraps.
    pub at_phantom: bool,
    pub pen: VTermPen,
    pub cursor_visible: bool,
    pub cursor_blink: bool,
    pub cursor_shape: u8,
}

impl SavedState {
    /// What is restored on each screen when nothing was saved: the default colors.
    fn unsaved(fg: VTermColor, bg: VTermColor) -> [Self; 2] {
        let mut saved = Self::default();
        saved.pen.fg = fg;
        saved.pen.bg = bg;
        [saved.clone(), saved]
    }
}

impl Default for SavedState {
    fn default() -> Self {
        Self {
            pos: VTermPos::default(),
            at_phantom: false,
            pen: VTermPen::default(),
            cursor_visible: true,
            cursor_blink: false,
            cursor_shape: 0,
        }
    }
}

// ============================================================================
// Temporary State
// ============================================================================

/// Temporary state for parsing
#[derive(Debug, Clone, Default)]
pub struct TempState {
    pub decrqss: [u8; 4],
    pub selection_mask: u16,
    pub selection_state: SelectionState,
    pub recv_partial: u32,
    pub send_partial: u32,
}

// ============================================================================
// Selection Info
// ============================================================================

/// Selection handling info
#[derive(Debug, Clone)]
pub struct SelectionInfo {
    pub callbacks: Option<*const VTermSelectionCallbacks>,
    pub user: *mut c_void,
    pub buffer: *mut c_char,
    pub buflen: usize,
}

impl Default for SelectionInfo {
    fn default() -> Self {
        Self {
            callbacks: None,
            user: ptr::null_mut(),
            buffer: ptr::null_mut(),
            buflen: 0,
        }
    }
}

// ============================================================================
// VTermState
// ============================================================================

/// Terminal state
pub struct VTermState {
    /// Back-reference to parent VTerm
    pub(crate) vt: *mut VTerm,

    /// State callbacks
    pub(crate) callbacks: Option<*const VTermStateCallbacks>,
    pub(crate) cbdata: *mut c_void,

    /// Fallback callbacks for unrecognized sequences
    pub(crate) fallbacks: Option<*const VTermStateFallbacks>,
    pub(crate) fbdata: *mut c_void,

    /// Terminal dimensions
    pub(crate) rows: c_int,
    pub(crate) cols: c_int,

    /// Current cursor position
    pub(crate) pos: VTermPos,

    /// True if we're on the "phantom" column to defer wraparound
    pub(crate) at_phantom: bool,

    /// Scroll region
    pub(crate) scrollregion_top: c_int,
    pub(crate) scrollregion_bottom: c_int, // -1 means unbounded
    pub(crate) scrollregion_left: c_int,
    pub(crate) scrollregion_right: c_int, // -1 means unbounded

    /// Tab stops (bitvector)
    pub(crate) tabstops: Vec<u8>,

    /// Line info for primary and altscreen
    pub(crate) lineinfos: [Option<Vec<VTermLineInfo>>; 2],
    /// Current lineinfo (points to primary or altscreen)
    pub(crate) lineinfo_idx: usize,

    /// Mouse state
    pub(crate) mouse_col: c_int,
    pub(crate) mouse_row: c_int,
    pub(crate) mouse_buttons: c_int,
    pub(crate) mouse_flags: c_int,
    pub(crate) mouse_protocol: MouseProtocol,

    /// Last glyph output for Unicode recombining (inline up to 6 chars)
    pub(crate) combine_chars: SmallVec<[u32; VTERM_MAX_CHARS_PER_CELL]>,
    pub(crate) combine_width: c_int,
    pub(crate) combine_pos: VTermPos,

    /// Terminal mode flags
    pub(crate) mode: VTermModeFlags,

    /// Character encoding state
    pub(crate) encoding: [VTermEncodingInstance; 4],
    pub(crate) encoding_utf8: VTermEncodingInstance,
    pub(crate) gl_set: c_int,
    pub(crate) gr_set: c_int,
    pub(crate) gsingle_set: c_int,
    pub(crate) g_is_dec_graphics: [bool; 4],

    /// Pen state
    pub(crate) pen: VTermPen,

    /// Default colors
    pub(crate) default_fg: VTermColor,
    pub(crate) default_bg: VTermColor,

    /// 16-color palette
    pub(crate) colors: [VTermColor; 16],

    /// Bold-is-highbright mode
    pub(crate) bold_is_highbright: bool,

    /// Protected cell flag
    pub(crate) protected_cell: bool,

    /// Saved state (DECSC/DECRC) of each screen
    pub(crate) saved: [SavedState; 2],

    /// Cursor of the primary screen when the other one was shown. The column is
    /// the width if the next character wraps.
    pub(crate) primary_pos: VTermPos,

    /// Whether the current line feed is there to wrap the text
    pub(crate) wrapping: bool,

    /// Temporary parsing state
    pub(crate) tmp: TempState,

    /// Selection handling
    pub(crate) selection: SelectionInfo,

    /// Graphics protocol handling
    pub(crate) graphics: GraphicsState,

    /// Streaming UTF-8 partial sequence buffer across chunk boundaries
    pub(crate) utf8_buf: [u8; 4],
    pub(crate) utf8_len: u8,
    pub(crate) utf8_expected: u8,
}

impl VTermState {
    /// Create a new VTermState
    pub fn new(vt: *mut VTerm, rows: c_int, cols: c_int) -> Self {
        // Initialize default colors
        let mut default_fg = VTermColor::rgb(240, 240, 240);
        let mut default_bg = VTermColor::rgb(0, 0, 0);
        unsafe {
            default_fg.type_ =
                (default_fg.type_ & !VTERM_COLOR_DEFAULT_MASK) | VTERM_COLOR_DEFAULT_FG;
            default_bg.type_ =
                (default_bg.type_ & !VTERM_COLOR_DEFAULT_MASK) | VTERM_COLOR_DEFAULT_BG;
        }

        // Initialize 16-color palette
        let mut colors = [VTermColor::default(); 16];
        for (i, color) in colors.iter_mut().enumerate() {
            if let Some(c) = lookup_default_color_ansi(i) {
                *color = c;
            }
        }

        // Initialize tab stops (every 8 columns) - O(1) using fill
        // Each byte represents 8 columns, bit 0 = column 0,8,16,...
        let tabstops_len = ((cols + 7) / 8) as usize;
        let tabstops = vec![0x01u8; tabstops_len];

        // Initialize line info
        let lineinfo_primary = vec![VTermLineInfo::default(); rows as usize];
        let lineinfo_alt = vec![VTermLineInfo::default(); rows as usize];

        // Initialize encoding instances
        let utf8_enc = vterm_lookup_encoding(VTermEncodingType::Utf8, b'u' as std::os::raw::c_char);
        let encoding_utf8 = VTermEncodingInstance {
            enc: utf8_enc,
            data: [0; 16],
        };

        // Initialize GL/GR sets to US-ASCII (Single94 with 'B' designation)
        let usascii_enc = vterm_lookup_encoding(VTermEncodingType::Single94, b'B' as std::os::raw::c_char);
        let encoding = [
            VTermEncodingInstance {
                enc: usascii_enc,
                data: [0; 16],
            },
            VTermEncodingInstance {
                enc: usascii_enc,
                data: [0; 16],
            },
            VTermEncodingInstance {
                enc: usascii_enc,
                data: [0; 16],
            },
            VTermEncodingInstance {
                enc: usascii_enc,
                data: [0; 16],
            },
        ];

        Self {
            vt,
            callbacks: None,
            cbdata: ptr::null_mut(),
            fallbacks: None,
            fbdata: ptr::null_mut(),
            rows,
            cols,
            pos: VTermPos::default(),
            at_phantom: false,
            scrollregion_top: 0,
            scrollregion_bottom: -1,
            scrollregion_left: 0,
            scrollregion_right: -1,
            tabstops,
            lineinfos: [Some(lineinfo_primary), Some(lineinfo_alt)],
            lineinfo_idx: BUFIDX_PRIMARY,
            mouse_col: 0,
            mouse_row: 0,
            mouse_buttons: 0,
            mouse_flags: 0,
            mouse_protocol: MouseProtocol::X10,
            combine_chars: SmallVec::new(),
            combine_width: 0,
            combine_pos: VTermPos::default(),
            mode: VTermModeFlags {
                autowrap: true,
                cursor_visible: true,
                ..Default::default()
            },
            encoding,
            encoding_utf8,
            gl_set: 0,
            gr_set: 2,
            gsingle_set: -1,
            g_is_dec_graphics: [false; 4],
            pen: VTermPen::default(),
            default_fg,
            default_bg,
            colors,
            bold_is_highbright: false,
            protected_cell: false,
            saved: SavedState::unsaved(default_fg, default_bg),
            primary_pos: VTermPos::default(),
            wrapping: false,
            tmp: TempState::default(),
            selection: SelectionInfo::default(),
            graphics: GraphicsState::new(),
            utf8_buf: [0; 4],
            utf8_len: 0,
            utf8_expected: 0,
        }
    }

    /// Get the effective scroll region bottom
    #[inline]
    pub fn scrollregion_bottom(&self) -> c_int {
        if self.scrollregion_bottom > -1 {
            self.scrollregion_bottom
        } else {
            self.rows
        }
    }

    /// Get the effective scroll region left
    #[inline]
    pub fn scrollregion_left(&self) -> c_int {
        if self.mode.leftrightmargin {
            self.scrollregion_left
        } else {
            0
        }
    }

    /// Get the effective scroll region right
    #[inline]
    pub fn scrollregion_right(&self) -> c_int {
        if self.mode.leftrightmargin && self.scrollregion_right > -1 {
            self.scrollregion_right
        } else {
            self.cols
        }
    }

    /// Get the width of a row (accounting for double-width lines)
    #[inline]
    pub fn row_width(&self, row: c_int) -> c_int {
        if let Some(ref lineinfo) = self.lineinfos[self.lineinfo_idx]
            && (row as usize) < lineinfo.len()
            && lineinfo[row as usize].doublewidth != 0
        {
            return self.cols / 2;
        }
        self.cols
    }

    /// Get the width of the current row
    #[inline]
    pub fn this_row_width(&self) -> c_int {
        self.row_width(self.pos.row)
    }

    /// Get current line info
    pub fn lineinfo(&self) -> Option<&[VTermLineInfo]> {
        self.lineinfos[self.lineinfo_idx].as_deref()
    }

    /// Get mutable line info
    pub fn lineinfo_mut(&mut self) -> Option<&mut [VTermLineInfo]> {
        self.lineinfos[self.lineinfo_idx].as_deref_mut()
    }

    /// Reset the terminal state
    pub fn reset(&mut self, hard: bool) {
        // Reset cursor position
        self.pos = VTermPos::default();
        self.at_phantom = false;

        // Reset scroll region
        self.scrollregion_top = 0;
        self.scrollregion_bottom = -1;
        self.scrollregion_left = 0;
        self.scrollregion_right = -1;

        // Reset mode flags
        self.mode = VTermModeFlags {
            autowrap: true,
            cursor_visible: true,
            ..Default::default()
        };

        // Reset encoding
        self.gl_set = 0;
        self.gr_set = 2;
        self.gsingle_set = -1;
        self.g_is_dec_graphics = [false; 4];

        // Reset pen
        self.pen = VTermPen::default();
        self.pen.fg = self.default_fg;
        self.pen.bg = self.default_bg;

        // Reset protected cell
        self.protected_cell = false;

        if hard {
            self.saved = SavedState::unsaved(self.default_fg, self.default_bg);

            // Reset tab stops (every 8 columns) - O(1) fill
            self.tabstops.fill(0x01);

            // Reset line info
            for lineinfo in self.lineinfos.iter_mut().flatten() {
                for info in lineinfo.iter_mut() {
                    *info = VTermLineInfo::default();
                }
            }

            // Reset mouse state
            self.mouse_col = 0;
            self.mouse_row = 0;
            self.mouse_buttons = 0;
            self.mouse_flags = 0;
            self.mouse_protocol = MouseProtocol::X10;

            self.combine_chars.clear();
            self.combine_width = 0;
            self.combine_pos = VTermPos::default();
        }

        // Call initpen callback
        if let Some(callbacks) = self.callbacks {
            unsafe {
                if let Some(initpen) = (*callbacks).initpen {
                    initpen(self.cbdata);
                }
            }
        }

        self.resetpen();
    }

    fn resetpen(&mut self) {
        use crate::pen::VTermAttr;

        self.pen.bold = false;
        self.call_setpenattr(VTermAttr::Bold, VTermValue { boolean: 0 });

        self.pen.underline = 0;
        self.call_setpenattr(VTermAttr::Underline, VTermValue { number: 0 });

        self.pen.underline_color = None;
        let color = self.pen.underline_color_value();
        self.call_setpenattr(VTermAttr::UnderlineColor, VTermValue { color });

        self.pen.italic = false;
        self.call_setpenattr(VTermAttr::Italic, VTermValue { boolean: 0 });

        self.pen.blink = false;
        self.call_setpenattr(VTermAttr::Blink, VTermValue { boolean: 0 });

        self.pen.reverse = false;
        self.call_setpenattr(VTermAttr::Reverse, VTermValue { boolean: 0 });

        self.pen.conceal = false;
        self.call_setpenattr(VTermAttr::Conceal, VTermValue { boolean: 0 });

        self.pen.strike = false;
        self.call_setpenattr(VTermAttr::Strike, VTermValue { boolean: 0 });

        self.pen.overline = false;
        self.call_setpenattr(VTermAttr::Overline, VTermValue { boolean: 0 });

        self.pen.font = 0;
        self.call_setpenattr(VTermAttr::Font, VTermValue { number: 0 });

        self.pen.small = false;
        self.call_setpenattr(VTermAttr::Small, VTermValue { boolean: 0 });

        self.pen.baseline = 0;
        self.call_setpenattr(VTermAttr::Baseline, VTermValue { number: 0 });

        self.pen.fg = self.default_fg;
        self.call_setpenattr(
            VTermAttr::Foreground,
            VTermValue {
                color: self.default_fg,
            },
        );

        self.pen.bg = self.default_bg;
        self.call_setpenattr(
            VTermAttr::Background,
            VTermValue {
                color: self.default_bg,
            },
        );
    }

    fn call_setpenattr(&self, attr: crate::pen::VTermAttr, val: VTermValue) {
        if let Some(callbacks) = self.callbacks {
            unsafe {
                if let Some(setpenattr) = (*callbacks).setpenattr {
                    let mut val_copy = val;
                    setpenattr(attr, &mut val_copy, self.cbdata);
                }
            }
        }
    }

    /// Set callbacks
    pub fn set_callbacks(&mut self, callbacks: *const VTermStateCallbacks, user: *mut c_void) {
        self.callbacks = if callbacks.is_null() {
            None
        } else {
            Some(callbacks)
        };
        self.cbdata = user;
    }

    /// Get callback data
    pub fn get_cbdata(&self) -> *mut c_void {
        self.cbdata
    }

    /// Set fallback callbacks
    pub fn set_fallbacks(&mut self, fallbacks: *const VTermStateFallbacks, user: *mut c_void) {
        self.fallbacks = if fallbacks.is_null() {
            None
        } else {
            Some(fallbacks)
        };
        self.fbdata = user;
    }

    /// Get fallback data
    pub fn get_fbdata(&self) -> *mut c_void {
        self.fbdata
    }

    /// Get cursor position
    pub fn get_cursorpos(&self) -> VTermPos {
        self.pos
    }

    /// Get default colors
    pub fn get_default_colors(&self) -> (VTermColor, VTermColor) {
        (self.default_fg, self.default_bg)
    }

    /// Set default colors
    pub fn set_default_colors(&mut self, fg: Option<&VTermColor>, bg: Option<&VTermColor>) {
        if let Some(fg) = fg {
            self.default_fg = *fg;
            unsafe {
                self.default_fg.type_ =
                    (self.default_fg.type_ & !VTERM_COLOR_DEFAULT_MASK) | VTERM_COLOR_DEFAULT_FG;
            }
        }
        if let Some(bg) = bg {
            self.default_bg = *bg;
            unsafe {
                self.default_bg.type_ =
                    (self.default_bg.type_ & !VTERM_COLOR_DEFAULT_MASK) | VTERM_COLOR_DEFAULT_BG;
            }
        }
        for saved in &mut self.saved {
            if saved.pen.fg.is_default_fg() {
                saved.pen.fg = self.default_fg;
            }
            if saved.pen.bg.is_default_bg() {
                saved.pen.bg = self.default_bg;
            }
        }
    }

    /// Get palette color
    pub fn get_palette_color(&self, index: c_int) -> Option<VTermColor> {
        if index >= 0 && (index as usize) < self.colors.len() {
            Some(self.colors[index as usize])
        } else {
            None
        }
    }

    /// Set palette color
    pub fn set_palette_color(&mut self, index: c_int, color: &VTermColor) {
        if index >= 0 && (index as usize) < self.colors.len() {
            self.colors[index as usize] = *color;
        }
    }

    /// Set bold-is-highbright mode
    pub fn set_bold_highbright(&mut self, bold_is_highbright: bool) {
        self.bold_is_highbright = bold_is_highbright;
    }

    /// Convert indexed color to RGB
    pub fn convert_color_to_rgb(&self, color: &mut VTermColor) {
        if color.is_indexed()
            && let Some(idx) = color.get_index()
        {
            let idx = idx as usize;
            if idx < 16 {
                // Use palette color
                let rgb = self.colors[idx];
                if let Some((r, g, b)) = rgb.get_rgb() {
                    *color = VTermColor::rgb(r, g, b);
                }
            } else if idx < 232 {
                // 216-color cube
                let i = idx - 16;
                let r = crate::pen::RAMP6[(i / 36) % 6];
                let g = crate::pen::RAMP6[(i / 6) % 6];
                let b = crate::pen::RAMP6[i % 6];
                *color = VTermColor::rgb(r, g, b);
            } else if idx < 256 {
                // 24 greyscales
                let grey = crate::pen::RAMP24[idx - 232];
                *color = VTermColor::rgb(grey, grey, grey);
            }
        }
    }

    /// Get line info for a row
    pub fn get_lineinfo(&self, row: c_int) -> Option<&VTermLineInfo> {
        if let Some(ref lineinfo) = self.lineinfos[self.lineinfo_idx]
            && row >= 0
            && (row as usize) < lineinfo.len()
        {
            return Some(&lineinfo[row as usize]);
        }
        None
    }

    /// Focus in event
    pub fn focus_in(&mut self) {
        if self.mode.report_focus {
            // Send focus in escape sequence
            if let Some(vt) = unsafe { self.vt.as_mut() } {
                vt.push_output(b"\x1b[I");
            }
        }
    }

    /// Focus out event
    pub fn focus_out(&mut self) {
        if self.mode.report_focus {
            // Send focus out escape sequence
            if let Some(vt) = unsafe { self.vt.as_mut() } {
                vt.push_output(b"\x1b[O");
            }
        }
    }

    /// Handle OSC (Operating System Command) sequences
    pub fn on_osc(&mut self, command: c_int, data: &[u8], is_final: bool) -> bool {
        if !is_final {
            return true;
        }

        match command {
            0 => {
                self.set_termprop_string(VTermProp::IconName, data);
                self.set_termprop_string(VTermProp::Title, data);
            }
            1 => {
                self.set_termprop_string(VTermProp::IconName, data);
            }
            2 => {
                self.set_termprop_string(VTermProp::Title, data);
            }
            4 => {
                self.handle_osc_4(data);
            }
            7 => {
                self.handle_osc_7(data);
            }
            8 => {
                self.handle_osc_8(data);
            }
            52 => {
                self.handle_osc_52(data);
            }
            104 => {
                self.handle_osc_104(data);
            }
            133 => {
                self.handle_osc_133(data);
            }
            1337 => {
                self.handle_osc_1337(data);
            }
            _ => {
                if let Some(fallbacks) = self.fallbacks {
                    unsafe {
                        if let Some(osc_cb) = (*fallbacks).osc {
                            let frag = VTermStringFragment {
                                str_: data.as_ptr() as *const c_char,
                                len: data.len(),
                                initial: true,
                                final_: true,
                            };
                            osc_cb(command, frag, self.fbdata);
                        }
                    }
                }
            }
        }
        true
    }

    fn set_termprop_string(&mut self, prop: VTermProp, data: &[u8]) {
        if let Some(callbacks) = self.callbacks {
            unsafe {
                if let Some(settermprop) = (*callbacks).settermprop {
                    let frag = VTermStringFragment {
                        str_: data.as_ptr() as *const c_char,
                        len: data.len(),
                        initial: true,
                        final_: true,
                    };
                    let mut val = VTermValue { string: frag };
                    settermprop(prop, &mut val, self.cbdata);
                }
            }
        }
    }

    fn handle_osc_4(&mut self, data: &[u8]) {
        let s = match std::str::from_utf8(data) {
            Ok(s) => s,
            Err(_) => return,
        };

        let mut parts = s.split(';');
        while let Some(index_str) = parts.next() {
            let color_spec = match parts.next() {
                Some(c) => c,
                None => break,
            };

            let index: usize = match index_str.parse() {
                Ok(i) if i < 256 => i,
                _ => continue,
            };

            if color_spec == "?" {
                if let Some(color) = self.get_256_color(index) {
                    self.send_osc_4_response(index, &color);
                }
            } else if let Some(color) = self.parse_color_spec(color_spec) {
                self.set_256_color(index, color);
            }
        }
    }

    fn handle_osc_7(&mut self, _data: &[u8]) {
    }

    fn handle_osc_8(&mut self, _data: &[u8]) {
    }

    fn handle_osc_52(&mut self, data: &[u8]) {
        let s = match std::str::from_utf8(data) {
            Ok(s) => s,
            Err(_) => return,
        };

        let mut parts = s.splitn(2, ';');
        let _clipboard = parts.next().unwrap_or("");
        let content = parts.next().unwrap_or("");

        if content == "?" {
            if let Some(selection_ptr) = self.selection.callbacks {
                unsafe {
                    if let Some(query) = (*selection_ptr).query {
                        query(VTermSelectionMask::Clipboard, self.selection.user);
                    }
                }
            }
        } else if let Some(selection_ptr) = self.selection.callbacks {
            unsafe {
                if let Some(set) = (*selection_ptr).set {
                    let frag = VTermStringFragment {
                        str_: content.as_ptr() as *const c_char,
                        len: content.len(),
                        initial: true,
                        final_: true,
                    };
                    set(VTermSelectionMask::Clipboard, frag, self.selection.user);
                }
            }
        }
    }

    fn handle_osc_104(&mut self, data: &[u8]) {
        if data.is_empty() {
            self.reset_all_colors();
            return;
        }

        let s = match std::str::from_utf8(data) {
            Ok(s) => s,
            Err(_) => return,
        };

        for index_str in s.split(';') {
            if let Ok(index) = index_str.parse::<usize>() {
                if index < 256 {
                    self.reset_color(index);
                }
            }
        }
    }

    fn handle_osc_133(&mut self, _data: &[u8]) {
    }

    fn handle_osc_1337(&mut self, data: &[u8]) {
        let s = match std::str::from_utf8(data) {
            Ok(s) => s,
            Err(_) => return,
        };

        if s.starts_with("File=") {
            let file_data = &s[5..];
            self.graphics.handle_iterm2(file_data.as_bytes());
        }
    }

    fn get_256_color(&self, index: usize) -> Option<VTermColor> {
        if index < 16 {
            Some(self.colors[index])
        } else if index < 232 {
            let i = index - 16;
            let r = crate::pen::RAMP6[(i / 36) % 6];
            let g = crate::pen::RAMP6[(i / 6) % 6];
            let b = crate::pen::RAMP6[i % 6];
            Some(VTermColor::rgb(r, g, b))
        } else if index < 256 {
            let grey = crate::pen::RAMP24[index - 232];
            Some(VTermColor::rgb(grey, grey, grey))
        } else {
            None
        }
    }

    fn set_256_color(&mut self, index: usize, color: VTermColor) {
        if index < 16 {
            self.colors[index] = color;
        }
    }

    fn reset_color(&mut self, index: usize) {
        if index < 16 {
            self.colors[index] = crate::pen::default_ansi_color(index as u8);
        }
    }

    fn reset_all_colors(&mut self) {
        for i in 0..16 {
            self.colors[i] = crate::pen::default_ansi_color(i as u8);
        }
    }

    fn send_osc_4_response(&self, index: usize, color: &VTermColor) {
        if let Some(vt) = unsafe { self.vt.as_mut() } {
            if let Some((r, g, b)) = color.get_rgb() {
                let mut buf = [0u8; 40];
                let len = write_osc_4_response(&mut buf, index, r, g, b);
                vt.push_output(&buf[..len]);
            }
        }
    }

    fn parse_color_spec(&self, spec: &str) -> Option<VTermColor> {
        if let Some(rgb) = spec.strip_prefix("rgb:") {
            let parts: Vec<&str> = rgb.split('/').collect();
            if parts.len() == 3 {
                let r = parse_hex_byte(parts[0].as_bytes())?;
                let g = parse_hex_byte(parts[1].as_bytes())?;
                let b = parse_hex_byte(parts[2].as_bytes())?;
                return Some(VTermColor::rgb(r, g, b));
            }
        } else if let Some(hex) = spec.strip_prefix('#') {
            let bytes = hex.as_bytes();
            if bytes.len() == 6 {
                let r = parse_hex_pair(bytes[0], bytes[1])?;
                let g = parse_hex_pair(bytes[2], bytes[3])?;
                let b = parse_hex_pair(bytes[4], bytes[5])?;
                return Some(VTermColor::rgb(r, g, b));
            } else if bytes.len() == 3 {
                let r = HEX_DECODE_LUT[bytes[0] as usize]? * 17;
                let g = HEX_DECODE_LUT[bytes[1] as usize]? * 17;
                let b = HEX_DECODE_LUT[bytes[2] as usize]? * 17;
                return Some(VTermColor::rgb(r, g, b));
            }
        }
        None
    }
}

static HEX_DECODE_LUT: [Option<u8>; 256] = {
    let mut lut = [None; 256];
    lut[b'0' as usize] = Some(0);
    lut[b'1' as usize] = Some(1);
    lut[b'2' as usize] = Some(2);
    lut[b'3' as usize] = Some(3);
    lut[b'4' as usize] = Some(4);
    lut[b'5' as usize] = Some(5);
    lut[b'6' as usize] = Some(6);
    lut[b'7' as usize] = Some(7);
    lut[b'8' as usize] = Some(8);
    lut[b'9' as usize] = Some(9);
    lut[b'a' as usize] = Some(10);
    lut[b'b' as usize] = Some(11);
    lut[b'c' as usize] = Some(12);
    lut[b'd' as usize] = Some(13);
    lut[b'e' as usize] = Some(14);
    lut[b'f' as usize] = Some(15);
    lut[b'A' as usize] = Some(10);
    lut[b'B' as usize] = Some(11);
    lut[b'C' as usize] = Some(12);
    lut[b'D' as usize] = Some(13);
    lut[b'E' as usize] = Some(14);
    lut[b'F' as usize] = Some(15);
    lut
};

#[inline]
fn parse_hex_pair(hi: u8, lo: u8) -> Option<u8> {
    let h = HEX_DECODE_LUT[hi as usize]?;
    let l = HEX_DECODE_LUT[lo as usize]?;
    Some((h << 4) | l)
}

#[inline]
fn parse_hex_byte(bytes: &[u8]) -> Option<u8> {
    if bytes.len() >= 2 {
        parse_hex_pair(bytes[0], bytes[1])
    } else if bytes.len() == 1 {
        let v = HEX_DECODE_LUT[bytes[0] as usize]?;
        Some((v << 4) | v)
    } else {
        None
    }
}

const HEX_CHARS: &[u8; 16] = b"0123456789abcdef";

#[inline]
fn write_osc_4_response(buf: &mut [u8], index: usize, r: u8, g: u8, b: u8) -> usize {
    buf[0] = 0x1b;
    buf[1] = b']';
    buf[2] = b'4';
    buf[3] = b';';
    let mut pos = 4;

    if index >= 100 {
        buf[pos] = b'0' + (index / 100) as u8;
        pos += 1;
    }
    if index >= 10 {
        buf[pos] = b'0' + ((index / 10) % 10) as u8;
        pos += 1;
    }
    buf[pos] = b'0' + (index % 10) as u8;
    pos += 1;

    buf[pos..pos + 5].copy_from_slice(b";rgb:");
    pos += 5;

    buf[pos] = HEX_CHARS[(r >> 4) as usize];
    buf[pos + 1] = HEX_CHARS[(r & 0xf) as usize];
    buf[pos + 2] = HEX_CHARS[(r >> 4) as usize];
    buf[pos + 3] = HEX_CHARS[(r & 0xf) as usize];
    buf[pos + 4] = b'/';
    pos += 5;

    buf[pos] = HEX_CHARS[(g >> 4) as usize];
    buf[pos + 1] = HEX_CHARS[(g & 0xf) as usize];
    buf[pos + 2] = HEX_CHARS[(g >> 4) as usize];
    buf[pos + 3] = HEX_CHARS[(g & 0xf) as usize];
    buf[pos + 4] = b'/';
    pos += 5;

    buf[pos] = HEX_CHARS[(b >> 4) as usize];
    buf[pos + 1] = HEX_CHARS[(b & 0xf) as usize];
    buf[pos + 2] = HEX_CHARS[(b >> 4) as usize];
    buf[pos + 3] = HEX_CHARS[(b & 0xf) as usize];
    pos += 4;

    buf[pos] = 0x1b;
    buf[pos + 1] = b'\\';
    pos + 2
}

// ============================================================================
// Helper Functions
// ============================================================================

/// Get the value type for a property
pub fn get_prop_type(prop: VTermProp) -> VTermValueType {
    match prop {
        VTermProp::CursorVisible => VTermValueType::Bool,
        VTermProp::CursorBlink => VTermValueType::Bool,
        VTermProp::AltScreen => VTermValueType::Bool,
        VTermProp::Title => VTermValueType::String,
        VTermProp::IconName => VTermValueType::String,
        VTermProp::Reverse => VTermValueType::Bool,
        VTermProp::CursorShape => VTermValueType::Int,
        VTermProp::Mouse => VTermValueType::Int,
        VTermProp::FocusReport => VTermValueType::Bool,
    }
}

// ============================================================================
// FFI Functions
// ============================================================================

/// Get the value type for a property
#[unsafe(no_mangle)]
pub extern "C" fn vterm_get_prop_type(prop: VTermProp) -> VTermValueType {
    get_prop_type(prop)
}

/// Obtain the state layer from a VTerm
#[unsafe(no_mangle)]
pub extern "C" fn vterm_obtain_state(vt: *mut VTerm) -> *mut VTermState {
    if vt.is_null() {
        return ptr::null_mut();
    }

    unsafe {
        let vt_ref = &mut *vt;

        // If state already exists, return it
        if let Some(ref mut state) = vt_ref.state {
            return state.as_mut() as *mut VTermState;
        }

        // Create new state
        let state = Box::new(VTermState::new(vt, vt_ref.rows, vt_ref.cols));
        vt_ref.state = Some(state);

        if let Some(ref mut state) = vt_ref.state {
            let state_ptr = state.as_mut() as *mut VTermState;

            // Set up parser callbacks to forward to state layer
            vt_ref.parser_set_callbacks(
                &parser_bridge::STATE_PARSER_CALLBACKS as *const _,
                state_ptr as *mut c_void,
            );

            state_ptr
        } else {
            ptr::null_mut()
        }
    }
}

/// Reset the state
#[unsafe(no_mangle)]
pub extern "C" fn vterm_state_reset(state: *mut VTermState, hard: c_int) {
    if state.is_null() {
        return;
    }
    unsafe {
        (*state).reset(hard != 0);
    }
}

/// Set state callbacks
#[unsafe(no_mangle)]
pub extern "C" fn vterm_state_set_callbacks(
    state: *mut VTermState,
    callbacks: *const VTermStateCallbacks,
    user: *mut c_void,
) {
    if state.is_null() {
        return;
    }
    unsafe {
        (*state).set_callbacks(callbacks, user);
    }
}

/// Get callback data
#[unsafe(no_mangle)]
pub extern "C" fn vterm_state_get_cbdata(state: *mut VTermState) -> *mut c_void {
    if state.is_null() {
        return ptr::null_mut();
    }
    unsafe { (*state).get_cbdata() }
}

/// Set fallback callbacks
#[unsafe(no_mangle)]
pub extern "C" fn vterm_state_set_unrecognised_fallbacks(
    state: *mut VTermState,
    fallbacks: *const VTermStateFallbacks,
    user: *mut c_void,
) {
    if state.is_null() {
        return;
    }
    unsafe {
        (*state).set_fallbacks(fallbacks, user);
    }
}

/// Get fallback data
#[unsafe(no_mangle)]
pub extern "C" fn vterm_state_get_unrecognised_fbdata(state: *mut VTermState) -> *mut c_void {
    if state.is_null() {
        return ptr::null_mut();
    }
    unsafe { (*state).get_fbdata() }
}

/// Get cursor position
#[unsafe(no_mangle)]
pub extern "C" fn vterm_state_get_cursorpos(state: *const VTermState, cursorpos: *mut VTermPos) {
    if state.is_null() || cursorpos.is_null() {
        return;
    }
    unsafe {
        *cursorpos = (*state).get_cursorpos();
    }
}

/// Get default colors
#[unsafe(no_mangle)]
pub extern "C" fn vterm_state_get_default_colors(
    state: *const VTermState,
    default_fg: *mut VTermColor,
    default_bg: *mut VTermColor,
) {
    if state.is_null() {
        return;
    }
    unsafe {
        let (fg, bg) = (*state).get_default_colors();
        if !default_fg.is_null() {
            *default_fg = fg;
        }
        if !default_bg.is_null() {
            *default_bg = bg;
        }
    }
}

/// Set default colors
#[unsafe(no_mangle)]
pub extern "C" fn vterm_state_set_default_colors(
    state: *mut VTermState,
    default_fg: *const VTermColor,
    default_bg: *const VTermColor,
) {
    if state.is_null() {
        return;
    }
    unsafe {
        let fg = if default_fg.is_null() {
            None
        } else {
            Some(&*default_fg)
        };
        let bg = if default_bg.is_null() {
            None
        } else {
            Some(&*default_bg)
        };
        (*state).set_default_colors(fg, bg);
    }
}

/// Get palette color
#[unsafe(no_mangle)]
pub extern "C" fn vterm_state_get_palette_color(
    state: *const VTermState,
    index: c_int,
    col: *mut VTermColor,
) {
    if state.is_null() || col.is_null() {
        return;
    }
    unsafe {
        if let Some(color) = (*state).get_palette_color(index) {
            *col = color;
        }
    }
}

/// Set palette color
#[unsafe(no_mangle)]
pub extern "C" fn vterm_state_set_palette_color(
    state: *mut VTermState,
    index: c_int,
    col: *const VTermColor,
) {
    if state.is_null() || col.is_null() {
        return;
    }
    unsafe {
        (*state).set_palette_color(index, &*col);
    }
}

/// Set bold-is-highbright mode
#[unsafe(no_mangle)]
pub extern "C" fn vterm_state_set_bold_highbright(
    state: *mut VTermState,
    bold_is_highbright: c_int,
) {
    if state.is_null() {
        return;
    }
    unsafe {
        (*state).set_bold_highbright(bold_is_highbright != 0);
    }
}

/// Convert color to RGB
#[unsafe(no_mangle)]
pub extern "C" fn vterm_state_convert_color_to_rgb(state: *const VTermState, col: *mut VTermColor) {
    if state.is_null() || col.is_null() {
        return;
    }
    unsafe {
        (*state).convert_color_to_rgb(&mut *col);
    }
}

/// Get pen attribute
#[unsafe(no_mangle)]
pub extern "C" fn vterm_state_get_penattr(
    state: *const VTermState,
    attr: VTermAttr,
    val: *mut VTermValue,
) -> c_int {
    if state.is_null() || val.is_null() {
        return 0;
    }
    unsafe {
        let pen = &(*state).pen;
        match attr {
            VTermAttr::Bold => {
                (*val).boolean = pen.bold as c_int;
                1
            }
            VTermAttr::UnderlineColor => {
                (*val).color = pen.underline_color_value();
                1
            }
            VTermAttr::Underline => {
                (*val).number = pen.underline as c_int;
                1
            }
            VTermAttr::Italic => {
                (*val).boolean = pen.italic as c_int;
                1
            }
            VTermAttr::Blink => {
                (*val).boolean = pen.blink as c_int;
                1
            }
            VTermAttr::Reverse => {
                (*val).boolean = pen.reverse as c_int;
                1
            }
            VTermAttr::Conceal => {
                (*val).boolean = pen.conceal as c_int;
                1
            }
            VTermAttr::Overline => {
                (*val).boolean = pen.overline as c_int;
                1
            }
            VTermAttr::Strike => {
                (*val).boolean = pen.strike as c_int;
                1
            }
            VTermAttr::Font => {
                (*val).number = pen.font as c_int;
                1
            }
            VTermAttr::Foreground => {
                (*val).color = pen.fg;
                1
            }
            VTermAttr::Background => {
                (*val).color = pen.bg;
                1
            }
            VTermAttr::Small => {
                (*val).boolean = pen.small as c_int;
                1
            }
            VTermAttr::Baseline => {
                (*val).number = pen.baseline as c_int;
                1
            }
        }
    }
}

/// Set terminal property
#[unsafe(no_mangle)]
pub extern "C" fn vterm_state_set_termprop(
    state: *mut VTermState,
    prop: VTermProp,
    val: *mut VTermValue,
) -> c_int {
    if state.is_null() || val.is_null() {
        return 0;
    }
    unsafe {
        let state_ref = &mut *state;
        match prop {
            VTermProp::CursorVisible => {
                state_ref.mode.cursor_visible = (*val).boolean != 0;
                1
            }
            VTermProp::CursorBlink => {
                state_ref.mode.cursor_blink = (*val).boolean != 0;
                1
            }
            VTermProp::AltScreen => {
                let alt = (*val).boolean != 0;
                state_ref.mode.alt_screen = alt;
                state_ref.lineinfo_idx = if alt {
                    BUFIDX_ALTSCREEN
                } else {
                    BUFIDX_PRIMARY
                };
                1
            }
            VTermProp::Reverse => {
                state_ref.mode.screen = (*val).boolean != 0;
                1
            }
            VTermProp::CursorShape => {
                state_ref.mode.cursor_shape = (*val).number as u8;
                1
            }
            VTermProp::Mouse => {
                let mouse = (*val).number;
                state_ref.mouse_flags = match mouse {
                    VTERM_PROP_MOUSE_CLICK => MOUSE_WANT_CLICK,
                    VTERM_PROP_MOUSE_DRAG => MOUSE_WANT_CLICK | MOUSE_WANT_DRAG,
                    VTERM_PROP_MOUSE_MOVE => MOUSE_WANT_CLICK | MOUSE_WANT_DRAG | MOUSE_WANT_MOVE,
                    _ => 0,
                };
                1
            }
            VTermProp::FocusReport => {
                state_ref.mode.report_focus = (*val).boolean != 0;
                1
            }
            VTermProp::Title | VTermProp::IconName => {
                // String properties - just acknowledge
                1
            }
        }
    }
}

/// Focus in event
#[unsafe(no_mangle)]
pub extern "C" fn vterm_state_focus_in(state: *mut VTermState) {
    if state.is_null() {
        return;
    }
    unsafe {
        (*state).focus_in();
    }
}

/// Focus out event
#[unsafe(no_mangle)]
pub extern "C" fn vterm_state_focus_out(state: *mut VTermState) {
    if state.is_null() {
        return;
    }
    unsafe {
        (*state).focus_out();
    }
}

/// Get line info
#[unsafe(no_mangle)]
pub extern "C" fn vterm_state_get_lineinfo(
    state: *const VTermState,
    row: c_int,
) -> *const VTermLineInfo {
    if state.is_null() {
        return ptr::null();
    }
    unsafe {
        match (*state).get_lineinfo(row) {
            Some(info) => info as *const VTermLineInfo,
            None => ptr::null(),
        }
    }
}

/// Set selection callbacks
#[unsafe(no_mangle)]
pub extern "C" fn vterm_state_set_selection_callbacks(
    state: *mut VTermState,
    callbacks: *const VTermSelectionCallbacks,
    user: *mut c_void,
    buffer: *mut c_char,
    buflen: usize,
) {
    if state.is_null() {
        return;
    }
    unsafe {
        (*state).selection.callbacks = if callbacks.is_null() {
            None
        } else {
            Some(callbacks)
        };
        (*state).selection.user = user;
        (*state).selection.buffer = buffer;
        (*state).selection.buflen = buflen;
    }
}

/// Send selection
#[unsafe(no_mangle)]
pub extern "C" fn vterm_state_send_selection(
    state: *mut VTermState,
    mask: VTermSelectionMask,
    frag: VTermStringFragment,
) {
    if state.is_null() {
        return;
    }
    unsafe {
        let state_ref = &mut *state;
        if let Some(callbacks) = state_ref.selection.callbacks
            && let Some(set_fn) = (*callbacks).set
        {
            set_fn(mask, frag, state_ref.selection.user);
        }
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_vterm_state_new() {
        let state = VTermState::new(ptr::null_mut(), 24, 80);
        assert_eq!(state.rows, 24);
        assert_eq!(state.cols, 80);
        assert_eq!(state.pos.row, 0);
        assert_eq!(state.pos.col, 0);
        assert!(state.mode.autowrap);
        assert!(state.mode.cursor_visible);
    }

    #[test]
    fn test_vterm_state_reset() {
        let mut state = VTermState::new(ptr::null_mut(), 24, 80);
        state.pos.row = 10;
        state.pos.col = 20;
        state.mode.autowrap = false;

        state.reset(false);

        assert_eq!(state.pos.row, 0);
        assert_eq!(state.pos.col, 0);
        assert!(state.mode.autowrap);
    }

    #[test]
    fn test_vterm_state_colors() {
        let mut state = VTermState::new(ptr::null_mut(), 24, 80);

        // Test default colors
        let (fg, bg) = state.get_default_colors();
        assert!(fg.is_default_fg());
        assert!(bg.is_default_bg());

        // Test palette colors
        let color = state.get_palette_color(0).unwrap();
        assert_eq!(color.get_rgb(), Some((0, 0, 0))); // Black

        let color = state.get_palette_color(1).unwrap();
        assert_eq!(color.get_rgb(), Some((224, 0, 0))); // Red
    }

    #[test]
    fn test_vterm_state_convert_color() {
        let state = VTermState::new(ptr::null_mut(), 24, 80);

        // Test indexed color conversion
        let mut color = VTermColor::indexed(1); // Red
        state.convert_color_to_rgb(&mut color);
        assert!(color.is_rgb());
        assert_eq!(color.get_rgb(), Some((224, 0, 0)));

        // Test 216-color cube
        let mut color = VTermColor::indexed(196); // Pure red in cube
        state.convert_color_to_rgb(&mut color);
        assert!(color.is_rgb());
        assert_eq!(color.get_rgb(), Some((255, 0, 0)));

        // Test greyscale
        let mut color = VTermColor::indexed(255); // White
        state.convert_color_to_rgb(&mut color);
        assert!(color.is_rgb());
        assert_eq!(color.get_rgb(), Some((255, 255, 255)));
    }

    #[test]
    fn test_vterm_state_scroll_region() {
        let state = VTermState::new(ptr::null_mut(), 24, 80);

        assert_eq!(state.scrollregion_bottom(), 24);
        assert_eq!(state.scrollregion_left(), 0);
        assert_eq!(state.scrollregion_right(), 80);
    }

    #[test]
    fn test_vterm_state_row_width() {
        let mut state = VTermState::new(ptr::null_mut(), 24, 80);

        // Normal row
        assert_eq!(state.row_width(0), 80);

        // Double-width row
        if let Some(ref mut lineinfo) = state.lineinfos[BUFIDX_PRIMARY] {
            lineinfo[0].doublewidth = 1;
        }
        assert_eq!(state.row_width(0), 40);
    }

    #[test]
    fn test_vterm_prop_type() {
        assert_eq!(
            get_prop_type(VTermProp::CursorVisible),
            VTermValueType::Bool
        );
        assert_eq!(get_prop_type(VTermProp::CursorShape), VTermValueType::Int);
        assert_eq!(get_prop_type(VTermProp::Title), VTermValueType::String);
    }

    #[test]
    fn test_vterm_mode_flags() {
        let mut state = VTermState::new(ptr::null_mut(), 24, 80);

        // Test initial state
        assert!(state.mode.autowrap);
        assert!(state.mode.cursor_visible);
        assert!(!state.mode.alt_screen);

        // Test setting properties
        let mut val = VTermValue { boolean: 0 };
        unsafe {
            vterm_state_set_termprop(&mut state, VTermProp::CursorVisible, &mut val);
        }
        assert!(!state.mode.cursor_visible);
    }

    #[test]
    fn test_ffi_null_safety() {
        // All FFI functions should handle null pointers gracefully
        unsafe {
            assert!(vterm_obtain_state(ptr::null_mut()).is_null());
            vterm_state_reset(ptr::null_mut(), 1);
            vterm_state_set_callbacks(ptr::null_mut(), ptr::null(), ptr::null_mut());
            assert!(vterm_state_get_cbdata(ptr::null_mut()).is_null());
            vterm_state_get_cursorpos(ptr::null(), ptr::null_mut());
            vterm_state_get_default_colors(ptr::null(), ptr::null_mut(), ptr::null_mut());
            vterm_state_set_default_colors(ptr::null_mut(), ptr::null(), ptr::null());
            vterm_state_get_palette_color(ptr::null(), 0, ptr::null_mut());
            vterm_state_set_palette_color(ptr::null_mut(), 0, ptr::null());
            vterm_state_set_bold_highbright(ptr::null_mut(), 0);
            vterm_state_convert_color_to_rgb(ptr::null(), ptr::null_mut());
            assert_eq!(
                vterm_state_get_penattr(ptr::null(), VTermAttr::Bold, ptr::null_mut()),
                0
            );
            assert_eq!(
                vterm_state_set_termprop(
                    ptr::null_mut(),
                    VTermProp::CursorVisible,
                    ptr::null_mut()
                ),
                0
            );
            vterm_state_focus_in(ptr::null_mut());
            vterm_state_focus_out(ptr::null_mut());
            assert!(vterm_state_get_lineinfo(ptr::null(), 0).is_null());
        }
    }

    #[test]
    fn test_osc_parse_color_spec_rgb() {
        let state = VTermState::new(ptr::null_mut(), 24, 80);
        
        let color = state.parse_color_spec("rgb:ff/00/80");
        assert!(color.is_some());
        let c = color.unwrap();
        assert_eq!(c.get_rgb(), Some((255, 0, 128)));
    }

    #[test]
    fn test_osc_parse_color_spec_hex() {
        let state = VTermState::new(ptr::null_mut(), 24, 80);
        
        let color = state.parse_color_spec("#ff0080");
        assert!(color.is_some());
        let c = color.unwrap();
        assert_eq!(c.get_rgb(), Some((255, 0, 128)));
        
        let color = state.parse_color_spec("#f08");
        assert!(color.is_some());
        let c = color.unwrap();
        assert_eq!(c.get_rgb(), Some((255, 0, 136)));
    }

    #[test]
    fn test_hex_lut_parsing() {
        assert_eq!(parse_hex_pair(b'0', b'0'), Some(0x00));
        assert_eq!(parse_hex_pair(b'f', b'f'), Some(0xff));
        assert_eq!(parse_hex_pair(b'F', b'F'), Some(0xff));
        assert_eq!(parse_hex_pair(b'a', b'B'), Some(0xab));
        assert_eq!(parse_hex_pair(b'1', b'2'), Some(0x12));
        assert_eq!(parse_hex_pair(b'g', b'0'), None);
        assert_eq!(parse_hex_pair(b'0', b'z'), None);
    }

    #[test]
    fn test_hex_byte_parsing() {
        assert_eq!(parse_hex_byte(b"ff"), Some(0xff));
        assert_eq!(parse_hex_byte(b"00"), Some(0x00));
        assert_eq!(parse_hex_byte(b"AB"), Some(0xab));
        assert_eq!(parse_hex_byte(b"f"), Some(0xff));
        assert_eq!(parse_hex_byte(b"0"), Some(0x00));
        assert_eq!(parse_hex_byte(b""), None);
    }

    #[test]
    fn test_osc_get_256_color() {
        let state = VTermState::new(ptr::null_mut(), 24, 80);
        
        let color = state.get_256_color(0);
        assert!(color.is_some());
        assert_eq!(color.unwrap().get_rgb(), Some((0, 0, 0)));
        
        let color = state.get_256_color(196);
        assert!(color.is_some());
        assert_eq!(color.unwrap().get_rgb(), Some((255, 0, 0)));
        
        let color = state.get_256_color(232);
        assert!(color.is_some());
        assert_eq!(color.unwrap().get_rgb(), Some((0, 0, 0)));
        
        let color = state.get_256_color(255);
        assert!(color.is_some());
        assert_eq!(color.unwrap().get_rgb(), Some((255, 255, 255)));
    }

    #[test]
    fn test_osc_reset_colors() {
        let mut state = VTermState::new(ptr::null_mut(), 24, 80);
        
        state.colors[0] = VTermColor::rgb(100, 100, 100);
        assert_eq!(state.colors[0].get_rgb(), Some((100, 100, 100)));
        
        state.reset_color(0);
        assert_eq!(state.colors[0].get_rgb(), Some((0, 0, 0)));
        
        state.colors[1] = VTermColor::rgb(50, 50, 50);
        state.reset_all_colors();
        assert_eq!(state.colors[1].get_rgb(), Some((224, 0, 0)));
    }

    #[test]
    fn test_osc_handler() {
        let mut state = VTermState::new(ptr::null_mut(), 24, 80);
        
        assert!(state.on_osc(0, b"Test Title", true));
        assert!(state.on_osc(1, b"Icon Name", true));
        assert!(state.on_osc(2, b"Window Title", true));
        assert!(state.on_osc(104, b"", true));
        assert!(state.on_osc(999, b"unknown", true));
    }
}
