# libvterm-rs: Rust Port of libvterm

## Project Overview

This project ports libvterm 0.3.3 (a C library for terminal emulation) to idiomatic, safe Rust. The goal is feature parity with zero-copy optimizations and Rust safety guarantees.

## Source Analysis: libvterm-0.3.3

### Architecture Overview

```
┌─────────────────────────────────────────────────────────────┐
│                        VTerm (Core)                         │
│  - Terminal dimensions (rows, cols)                         │
│  - Mode flags (utf8, ctrl8bit)                              │
│  - Output buffer management                                 │
│  - Allocator abstraction                                    │
├─────────────────────────────────────────────────────────────┤
│                     Parser Layer                            │
│  - State machine (NORMAL, CSI_*, OSC, DCS, APC, PM, SOS)   │
│  - Escape sequence parsing                                  │
│  - Callbacks for text, control, escape, csi, osc, dcs      │
├─────────────────────────────────────────────────────────────┤
│                     State Layer                             │
│  - Cursor position & movement                               │
│  - Scroll regions                                           │
│  - Tab stops                                                │
│  - Mode flags (autowrap, origin, insert, etc.)             │
│  - Character encoding (GL/GR sets)                         │
│  - Pen attributes (colors, bold, italic, etc.)             │
│  - Mouse state                                              │
│  - Selection handling                                       │
├─────────────────────────────────────────────────────────────┤
│                    Screen Layer                             │
│  - Cell buffer (primary + altscreen)                        │
│  - Damage tracking                                          │
│  - Scrollback buffer integration                            │
│  - Reflow support                                           │
└─────────────────────────────────────────────────────────────┘
```

### File Structure (C Source)

| File | Lines | Responsibility |
|------|-------|----------------|
| `vterm.c` | 431 | Core VTerm struct, allocator, output buffer, utilities |
| `parser.c` | 403 | ANSI/VT escape sequence state machine |
| `state.c` | 2100+ | Terminal state, cursor, modes, CSI/OSC handlers |
| `screen.c` | 1192 | Screen buffer, damage tracking, reflow |
| `pen.c` | 608 | SGR (Select Graphic Rendition) - colors, attributes |
| `encoding.c` | 231 | UTF-8 decoder, character set switching |
| `unicode.c` | 314 | Unicode width calculation, combining chars |
| `keyboard.c` | 227 | Keyboard input → escape sequence generation |
| `mouse.c` | 100 | Mouse input → escape sequence generation |

### Key Data Structures

#### VTerm (vterm_internal.h:176-249)
```c
struct VTerm {
    const VTermAllocatorFunctions *allocator;
    void *allocdata;
    int rows, cols;
    struct { unsigned int utf8:1; unsigned int ctrl8bit:1; } mode;
    struct { /* parser state */ } parser;
    VTermOutputCallback *outfunc;
    char *outbuffer, *tmpbuffer;
    VTermState *state;
    VTermScreen *screen;
};
```

#### VTermState (vterm_internal.h:55-174)
- Cursor position, scroll regions
- Mode flags (20+ boolean flags)
- Encoding instances (GL/GR character sets)
- Pen state (colors, attributes)
- Mouse state
- Saved cursor state

#### VTermScreen (screen.c:44-74)
- Cell buffers (primary + altscreen)
- Damage tracking rectangles
- Pending scroll operations
- Reflow flag

#### ScreenCell (screen.c:38-42)
```c
typedef struct {
    uint32_t chars[VTERM_MAX_CHARS_PER_CELL];  // 6 chars max
    ScreenPen pen;
} ScreenCell;
```

### Parser State Machine

```
NORMAL ──ESC──> (in_esc=true)
         │
         ├──[──> CSI_LEADER ──> CSI_ARGS ──> CSI_INTERMED ──> execute
         ├──]──> OSC_COMMAND ──> OSC (string state)
         ├──P──> DCS_COMMAND ──> DCS (string state)
         ├──^──> PM (string state)
         ├──_──> APC (string state)
         └──X──> SOS (string state)
```

### Public API Surface

**Core:**
- `vterm_new()`, `vterm_build()`, `vterm_free()`
- `vterm_get_size()`, `vterm_set_size()`
- `vterm_input_write()` - main input processing
- `vterm_output_read()` - read generated output

**State Layer:**
- `vterm_obtain_state()`, `vterm_state_reset()`
- `vterm_state_set_callbacks()` - 12 callback types
- Cursor, pen, color management functions

**Screen Layer:**
- `vterm_obtain_screen()`, `vterm_screen_reset()`
- `vterm_screen_set_callbacks()` - 9 callback types
- `vterm_screen_get_cell()`, `vterm_screen_get_text()`
- Damage management, altscreen, reflow

**Input:**
- `vterm_keyboard_unichar()`, `vterm_keyboard_key()`
- `vterm_mouse_move()`, `vterm_mouse_button()`

---

## Rust Port Design

### Module Structure

```
src/
├── lib.rs              # Public API, re-exports
├── ffi.rs              # C FFI compatible functions (#[no_mangle] extern "C")
├── vterm.rs            # VTerm core struct
├── parser/
│   ├── mod.rs          # Parser state machine
│   └── csi.rs          # CSI argument parsing
├── state/
│   ├── mod.rs          # VTermState
│   ├── cursor.rs       # Cursor movement
│   ├── modes.rs        # Terminal modes
│   └── handlers.rs     # CSI/OSC/DCS handlers
├── screen/
│   ├── mod.rs          # VTermScreen
│   ├── cell.rs         # ScreenCell
│   ├── damage.rs       # Damage tracking
│   └── reflow.rs       # Line reflow
├── pen.rs              # Pen attributes, SGR
├── color.rs            # VTermColor (RGB/Indexed)
├── encoding/
│   ├── mod.rs          # Encoding trait
│   ├── utf8.rs         # UTF-8 decoder
│   └── charsets.rs     # DEC special graphics, etc.
├── unicode.rs          # Width, combining detection
├── input/
│   ├── keyboard.rs     # Keyboard → escape sequences
│   └── mouse.rs        # Mouse → escape sequences
└── types.rs            # Pos, Rect, common types

tests/
├── harness.rs          # Test harness (port of t/harness.c)
├── parser_tests.rs     # Parser tests (02parser.test)
├── state_tests.rs      # State tests (10-40 series)
├── screen_tests.rs     # Screen tests (60-69 series)
└── compat_tests.rs     # Compatibility tests (90 series)
```

### Key Design Decisions

#### 1. Memory Safety
```rust
// Instead of raw pointers + manual allocation:
pub struct VTerm {
    state: Option<Box<VTermState>>,
    screen: Option<Box<VTermScreen>>,
    // ...
}

// Cell buffer as Vec instead of malloc'd array:
pub struct VTermScreen {
    buffers: [Option<Vec<ScreenCell>>; 2],
    // ...
}
```

#### 2. Zero-Copy Input Processing
```rust
// Parser works on borrowed slices:
impl VTerm {
    pub fn input_write(&mut self, bytes: &[u8]) -> usize {
        // Process without copying input
    }
}
```

#### 3. Callbacks as Traits
```rust
pub trait StateCallbacks {
    fn putglyph(&mut self, info: &GlyphInfo, pos: Pos) -> bool { false }
    fn movecursor(&mut self, pos: Pos, oldpos: Pos, visible: bool) -> bool { false }
    fn scrollrect(&mut self, rect: Rect, downward: i32, rightward: i32) -> bool { false }
    fn erase(&mut self, rect: Rect, selective: bool) -> bool { false }
    // ... etc
}
```

#### 4. Type-Safe Enums
```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParserState {
    Normal,
    CsiLeader,
    CsiArgs,
    CsiIntermed,
    DcsCommand,
    OscCommand,
    Osc,
    Dcs,
    Apc,
    Pm,
    Sos,
}

#[derive(Debug, Clone, Copy)]
pub enum Color {
    Rgb { r: u8, g: u8, b: u8 },
    Indexed(u8),
    DefaultFg,
    DefaultBg,
}
```

#### 5. Error Handling
```rust
pub type Result<T> = std::result::Result<T, VTermError>;

#[derive(Debug, thiserror::Error)]
pub enum VTermError {
    #[error("Invalid size: {rows}x{cols}")]
    InvalidSize { rows: i32, cols: i32 },
    #[error("Buffer overflow")]
    BufferOverflow,
    // ...
}
```

---

## Implementation Priority

### Phase 1: Core Types & Parser

#### 1.1 Basic Types (`src/types.rs`)
- [ ] `VTermPos` struct with `#[repr(C)]`
- [ ] `VTermRect` struct with `#[repr(C)]`
- [ ] `vterm_pos_cmp()` inline function
- [ ] `vterm_rect_contains()` inline function
- [ ] `vterm_rect_move()` inline function

**FFI Functions:**
```rust
// No direct FFI - types used by other FFI functions
```

#### 1.2 Color Types (`src/color.rs`)
- [ ] `VTermColorType` enum (RGB, Indexed, DefaultFg, DefaultBg)
- [ ] `VTermColor` union with `#[repr(C)]`
- [ ] `VTermColorRGB` struct
- [ ] `VTermColorIndexed` struct
- [ ] `vterm_color_rgb()` helper
- [ ] `vterm_color_indexed()` helper
- [ ] `VTERM_COLOR_IS_*` macro equivalents

**FFI Functions:**
```rust
#[no_mangle] pub extern "C" fn vterm_color_is_equal(a: *const VTermColor, b: *const VTermColor) -> c_int;
```

#### 1.3 Core VTerm (`src/vterm.rs`)
- [ ] `VTerm` struct definition
- [ ] `VTermBuilder` struct with `#[repr(C)]`
- [ ] `VTermAllocatorFunctions` struct (for C compatibility)
- [ ] `VTermOutputCallback` type alias
- [ ] Output buffer management
- [ ] Temporary buffer management

**FFI Functions:**
```rust
#[no_mangle] pub extern "C" fn vterm_new(rows: c_int, cols: c_int) -> *mut VTerm;
#[no_mangle] pub extern "C" fn vterm_build(builder: *const VTermBuilder) -> *mut VTerm;
#[no_mangle] pub extern "C" fn vterm_new_with_allocator(rows: c_int, cols: c_int, funcs: *mut VTermAllocatorFunctions, allocdata: *mut c_void) -> *mut VTerm;
#[no_mangle] pub extern "C" fn vterm_free(vt: *mut VTerm);
#[no_mangle] pub extern "C" fn vterm_get_size(vt: *const VTerm, rowsp: *mut c_int, colsp: *mut c_int);
#[no_mangle] pub extern "C" fn vterm_set_size(vt: *mut VTerm, rows: c_int, cols: c_int);
#[no_mangle] pub extern "C" fn vterm_get_utf8(vt: *const VTerm) -> c_int;
#[no_mangle] pub extern "C" fn vterm_set_utf8(vt: *mut VTerm, is_utf8: c_int);
#[no_mangle] pub extern "C" fn vterm_output_set_callback(vt: *mut VTerm, func: VTermOutputCallback, user: *mut c_void);
#[no_mangle] pub extern "C" fn vterm_output_get_buffer_size(vt: *const VTerm) -> size_t;
#[no_mangle] pub extern "C" fn vterm_output_get_buffer_current(vt: *const VTerm) -> size_t;
#[no_mangle] pub extern "C" fn vterm_output_get_buffer_remaining(vt: *const VTerm) -> size_t;
#[no_mangle] pub extern "C" fn vterm_output_read(vt: *mut VTerm, buffer: *mut c_char, len: size_t) -> size_t;
#[no_mangle] pub extern "C" fn vterm_check_version(major: c_int, minor: c_int);
```

#### 1.4 Parser (`src/parser/mod.rs`, `src/parser/csi.rs`)
- [ ] `ParserState` enum
- [ ] Parser state machine implementation
- [ ] `VTermParserCallbacks` struct with `#[repr(C)]`
- [ ] CSI argument parsing (CSI_ARG_*, flags)
- [ ] `VTermStringFragment` struct
- [ ] Text callback handling
- [ ] Control character handling
- [ ] Escape sequence handling
- [ ] CSI sequence handling
- [ ] OSC sequence handling
- [ ] DCS sequence handling
- [ ] APC/PM/SOS handling

**FFI Functions:**
```rust
#[no_mangle] pub extern "C" fn vterm_input_write(vt: *mut VTerm, bytes: *const c_char, len: size_t) -> size_t;
#[no_mangle] pub extern "C" fn vterm_parser_set_callbacks(vt: *mut VTerm, callbacks: *const VTermParserCallbacks, user: *mut c_void);
#[no_mangle] pub extern "C" fn vterm_parser_get_cbdata(vt: *mut VTerm) -> *mut c_void;
#[no_mangle] pub extern "C" fn vterm_parser_set_emit_nul(vt: *mut VTerm, emit: bool);
```

#### 1.5 UTF-8 Encoding (`src/encoding/utf8.rs`)
- [ ] `VTermEncodingType` enum
- [ ] `VTermEncoding` trait/struct
- [ ] UTF-8 decoder state machine
- [ ] `UTF8DecoderData` struct
- [ ] Overlong sequence detection
- [ ] Invalid codepoint handling

**FFI Functions:**
```rust
#[no_mangle] pub extern "C" fn vterm_lookup_encoding(type_: VTermEncodingType, designation: c_char) -> *mut VTermEncoding;
```

#### 1.6 Phase 1 Tests
- [ ] Port `02parser.test` → `tests/parser_tests.rs`
- [ ] Port `03encoding_utf8.test` → `tests/encoding_tests.rs`
- [ ] Basic harness for INIT, UTF8, WANTPARSER, PUSH commands

---

### Phase 2: State Layer

#### 2.1 Pen Attributes (`src/pen.rs`)
- [ ] `VTermAttr` enum with `#[repr(C)]`
- [ ] `VTermValue` union with `#[repr(C)]`
- [ ] `VTermValueType` enum
- [ ] `ScreenPen` struct (internal)
- [ ] ANSI color table (16 colors)
- [ ] 256-color palette lookup
- [ ] RGB color support
- [ ] SGR (Select Graphic Rendition) parsing
- [ ] Pen state save/restore

**FFI Functions:**
```rust
#[no_mangle] pub extern "C" fn vterm_get_attr_type(attr: VTermAttr) -> VTermValueType;
```

#### 2.2 State Core (`src/state/mod.rs`)
- [ ] `VTermState` struct
- [ ] `VTermStateCallbacks` struct with `#[repr(C)]`
- [ ] `VTermStateFallbacks` struct with `#[repr(C)]`
- [ ] State initialization
- [ ] Hard/soft reset
- [ ] Callback dispatch

**FFI Functions:**
```rust
#[no_mangle] pub extern "C" fn vterm_obtain_state(vt: *mut VTerm) -> *mut VTermState;
#[no_mangle] pub extern "C" fn vterm_state_reset(state: *mut VTermState, hard: c_int);
#[no_mangle] pub extern "C" fn vterm_state_set_callbacks(state: *mut VTermState, callbacks: *const VTermStateCallbacks, user: *mut c_void);
#[no_mangle] pub extern "C" fn vterm_state_get_cbdata(state: *mut VTermState) -> *mut c_void;
#[no_mangle] pub extern "C" fn vterm_state_set_unrecognised_fallbacks(state: *mut VTermState, fallbacks: *const VTermStateFallbacks, user: *mut c_void);
#[no_mangle] pub extern "C" fn vterm_state_get_unrecognised_fbdata(state: *mut VTermState) -> *mut c_void;
```

#### 2.3 Cursor Operations (`src/state/cursor.rs`)
- [ ] Cursor position tracking
- [ ] Cursor movement (CUU, CUD, CUF, CUB, etc.)
- [ ] Cursor save/restore (DECSC/DECRC)
- [ ] Origin mode handling
- [ ] Scroll region awareness

**FFI Functions:**
```rust
#[no_mangle] pub extern "C" fn vterm_state_get_cursorpos(state: *const VTermState, cursorpos: *mut VTermPos);
```

#### 2.4 Terminal Modes (`src/state/modes.rs`)
- [ ] `VTermProp` enum with `#[repr(C)]`
- [ ] Mode flags struct (20+ flags)
- [ ] DECSET/DECRST handling
- [ ] SM/RM handling
- [ ] Mode query (DECRQM)

**FFI Functions:**
```rust
#[no_mangle] pub extern "C" fn vterm_get_prop_type(prop: VTermProp) -> VTermValueType;
#[no_mangle] pub extern "C" fn vterm_state_set_termprop(state: *mut VTermState, prop: VTermProp, val: *mut VTermValue) -> c_int;
#[no_mangle] pub extern "C" fn vterm_state_focus_in(state: *mut VTermState);
#[no_mangle] pub extern "C" fn vterm_state_focus_out(state: *mut VTermState);
```

#### 2.5 Color Management
- [ ] Default colors get/set
- [ ] Palette colors get/set
- [ ] Color to RGB conversion
- [ ] Bold-is-bright mode

**FFI Functions:**
```rust
#[no_mangle] pub extern "C" fn vterm_state_get_default_colors(state: *const VTermState, default_fg: *mut VTermColor, default_bg: *mut VTermColor);
#[no_mangle] pub extern "C" fn vterm_state_set_default_colors(state: *mut VTermState, default_fg: *const VTermColor, default_bg: *const VTermColor);
#[no_mangle] pub extern "C" fn vterm_state_get_palette_color(state: *const VTermState, index: c_int, col: *mut VTermColor);
#[no_mangle] pub extern "C" fn vterm_state_set_palette_color(state: *mut VTermState, index: c_int, col: *const VTermColor);
#[no_mangle] pub extern "C" fn vterm_state_set_bold_highbright(state: *mut VTermState, bold_is_highbright: c_int);
#[no_mangle] pub extern "C" fn vterm_state_convert_color_to_rgb(state: *const VTermState, col: *mut VTermColor);
#[no_mangle] pub extern "C" fn vterm_state_get_penattr(state: *const VTermState, attr: VTermAttr, val: *mut VTermValue) -> c_int;
```

#### 2.6 CSI/OSC Handlers (`src/state/handlers.rs`)
- [ ] `VTermGlyphInfo` struct with `#[repr(C)]`
- [ ] `VTermLineInfo` struct with `#[repr(C)]`
- [ ] `VTermStateFields` struct with `#[repr(C)]`
- [ ] Putglyph callback
- [ ] Erase operations (ED, EL, ECH)
- [ ] Insert/Delete (ICH, DCH, IL, DL)
- [ ] Scroll operations
- [ ] Tab handling
- [ ] Line info management

**FFI Functions:**
```rust
#[no_mangle] pub extern "C" fn vterm_state_get_lineinfo(state: *const VTermState, row: c_int) -> *const VTermLineInfo;
```

#### 2.7 Selection Handling
- [ ] `VTermSelectionMask` enum
- [ ] `VTermSelectionCallbacks` struct with `#[repr(C)]`
- [ ] Selection set/query

**FFI Functions:**
```rust
#[no_mangle] pub extern "C" fn vterm_state_set_selection_callbacks(state: *mut VTermState, callbacks: *const VTermSelectionCallbacks, user: *mut c_void, buffer: *mut c_char, buflen: size_t);
#[no_mangle] pub extern "C" fn vterm_state_send_selection(state: *mut VTermState, mask: VTermSelectionMask, frag: VTermStringFragment);
```

#### 2.8 Character Encoding (`src/encoding/mod.rs`, `src/encoding/charsets.rs`)
- [ ] GL/GR character set switching
- [ ] DEC Special Graphics charset
- [ ] UK charset
- [ ] US-ASCII charset

#### 2.9 Phase 2 Tests
- [ ] Port `10state_putglyph.test`
- [ ] Port `11state_movecursor.test`
- [ ] Port `12state_scroll.test`
- [ ] Port `13state_edit.test`
- [ ] Port `14state_encoding.test`
- [ ] Port `15state_mode.test`
- [ ] Port `16state_resize.test`
- [ ] Port `17state_mouse.test`
- [ ] Port `18state_termprops.test`
- [ ] Port `20state_wrapping.test`
- [ ] Port `21state_tabstops.test`
- [ ] Port `22state_save.test`
- [ ] Port `25state_input.test`
- [ ] Port `26state_query.test`
- [ ] Port `27state_reset.test`
- [ ] Port `28state_dbl_wh.test`
- [ ] Port `29state_fallback.test`
- [ ] Port `30state_pen.test`
- [ ] Port `31state_rep.test`
- [ ] Port `32state_flow.test`
- [ ] Port `40state_selection.test`

---

### Phase 3: Screen Layer

#### 3.1 Screen Cell (`src/screen/cell.rs`)
- [ ] `ScreenCell` struct (internal)
- [ ] `VTermScreenCell` struct with `#[repr(C)]`
- [ ] `VTermScreenCellAttrs` struct with `#[repr(C)]`
- [ ] Cell clear operation
- [ ] Cell copy operation

#### 3.2 Screen Core (`src/screen/mod.rs`)
- [ ] `VTermScreen` struct
- [ ] `VTermScreenCallbacks` struct with `#[repr(C)]`
- [ ] Primary buffer allocation
- [ ] Altscreen buffer (lazy allocation)
- [ ] Screen initialization
- [ ] Hard/soft reset

**FFI Functions:**
```rust
#[no_mangle] pub extern "C" fn vterm_obtain_screen(vt: *mut VTerm) -> *mut VTermScreen;
#[no_mangle] pub extern "C" fn vterm_screen_reset(screen: *mut VTermScreen, hard: c_int);
#[no_mangle] pub extern "C" fn vterm_screen_set_callbacks(screen: *mut VTermScreen, callbacks: *const VTermScreenCallbacks, user: *mut c_void);
#[no_mangle] pub extern "C" fn vterm_screen_get_cbdata(screen: *mut VTermScreen) -> *mut c_void;
#[no_mangle] pub extern "C" fn vterm_screen_set_unrecognised_fallbacks(screen: *mut VTermScreen, fallbacks: *const VTermStateFallbacks, user: *mut c_void);
#[no_mangle] pub extern "C" fn vterm_screen_get_unrecognised_fbdata(screen: *mut VTermScreen) -> *mut c_void;
#[no_mangle] pub extern "C" fn vterm_screen_enable_altscreen(screen: *mut VTermScreen, altscreen: c_int);
#[no_mangle] pub extern "C" fn vterm_screen_enable_reflow(screen: *mut VTermScreen, reflow: bool);
```

#### 3.3 Cell Access
- [ ] Get cell at position
- [ ] Get characters from rect
- [ ] Get text from rect (UTF-8)
- [ ] EOL detection
- [ ] Attrs extent calculation

**FFI Functions:**
```rust
#[no_mangle] pub extern "C" fn vterm_screen_get_cell(screen: *const VTermScreen, pos: VTermPos, cell: *mut VTermScreenCell) -> c_int;
#[no_mangle] pub extern "C" fn vterm_screen_get_chars(screen: *const VTermScreen, chars: *mut u32, len: size_t, rect: VTermRect) -> size_t;
#[no_mangle] pub extern "C" fn vterm_screen_get_text(screen: *const VTermScreen, str_: *mut c_char, len: size_t, rect: VTermRect) -> size_t;
#[no_mangle] pub extern "C" fn vterm_screen_is_eol(screen: *const VTermScreen, pos: VTermPos) -> c_int;
#[no_mangle] pub extern "C" fn vterm_screen_get_attrs_extent(screen: *const VTermScreen, extent: *mut VTermRect, pos: VTermPos, attrs: VTermAttrMask) -> c_int;
#[no_mangle] pub extern "C" fn vterm_screen_convert_color_to_rgb(screen: *const VTermScreen, col: *mut VTermColor);
#[no_mangle] pub extern "C" fn vterm_screen_set_default_colors(screen: *mut VTermScreen, default_fg: *const VTermColor, default_bg: *const VTermColor);
```

#### 3.4 Damage Tracking (`src/screen/damage.rs`)
- [ ] `VTermDamageSize` enum with `#[repr(C)]`
- [ ] `VTermAttrMask` enum with `#[repr(C)]`
- [ ] Damage rect tracking
- [ ] Damage merge modes (CELL, ROW, SCREEN, SCROLL)
- [ ] Pending scroll tracking
- [ ] Damage flush

**FFI Functions:**
```rust
#[no_mangle] pub extern "C" fn vterm_screen_flush_damage(screen: *mut VTermScreen);
#[no_mangle] pub extern "C" fn vterm_screen_set_damage_merge(screen: *mut VTermScreen, size: VTermDamageSize);
```

#### 3.5 Scrollback Buffer
- [ ] sb_pushline callback
- [ ] sb_popline callback
- [ ] sb_clear callback

#### 3.6 Reflow (`src/screen/reflow.rs`)
- [ ] Line continuation tracking
- [ ] Resize with reflow
- [ ] Content preservation during resize

#### 3.7 Utility Functions
- [ ] Scroll rect operation
- [ ] Copy cells operation

**FFI Functions:**
```rust
#[no_mangle] pub extern "C" fn vterm_scroll_rect(rect: VTermRect, downward: c_int, rightward: c_int, moverect: Option<extern "C" fn(VTermRect, VTermRect, *mut c_void) -> c_int>, eraserect: Option<extern "C" fn(VTermRect, c_int, *mut c_void) -> c_int>, user: *mut c_void);
#[no_mangle] pub extern "C" fn vterm_copy_cells(dest: VTermRect, src: VTermRect, copycell: Option<extern "C" fn(VTermPos, VTermPos, *mut c_void)>, user: *mut c_void);
```

#### 3.8 Phase 3 Tests
- [ ] Port `60screen_ascii.test`
- [ ] Port `61screen_unicode.test`
- [ ] Port `62screen_damage.test`
- [ ] Port `63screen_resize.test`
- [ ] Port `64screen_pen.test`
- [ ] Port `65screen_protect.test`
- [ ] Port `66screen_extent.test`
- [ ] Port `67screen_dbl_wh.test`
- [ ] Port `68screen_termprops.test`
- [ ] Port `69screen_reflow.test`
- [ ] Port `69screen_sb_clear.test`

---

### Phase 4: Input Generation

#### 4.1 Keyboard Input (`src/input/keyboard.rs`)
- [ ] `VTermKey` enum with `#[repr(C)]`
- [ ] `VTermModifier` enum with `#[repr(C)]`
- [ ] Key to escape sequence mapping
- [ ] Function key handling (F1-F12)
- [ ] Keypad handling
- [ ] Modifier handling (Shift, Ctrl, Alt)
- [ ] Unicode character input
- [ ] Bracketed paste mode

**FFI Functions:**
```rust
#[no_mangle] pub extern "C" fn vterm_keyboard_unichar(vt: *mut VTerm, c: u32, mod_: VTermModifier);
#[no_mangle] pub extern "C" fn vterm_keyboard_key(vt: *mut VTerm, key: VTermKey, mod_: VTermModifier);
#[no_mangle] pub extern "C" fn vterm_keyboard_start_paste(vt: *mut VTerm);
#[no_mangle] pub extern "C" fn vterm_keyboard_end_paste(vt: *mut VTerm);
```

#### 4.2 Mouse Input (`src/input/mouse.rs`)
- [ ] Mouse protocol enum (X10, UTF8, SGR, RXVT)
- [ ] Mouse move handling
- [ ] Mouse button handling
- [ ] Mouse tracking modes
- [ ] Coordinate encoding

**FFI Functions:**
```rust
#[no_mangle] pub extern "C" fn vterm_mouse_move(vt: *mut VTerm, row: c_int, col: c_int, mod_: VTermModifier);
#[no_mangle] pub extern "C" fn vterm_mouse_button(vt: *mut VTerm, button: c_int, pressed: bool, mod_: VTermModifier);
```

#### 4.3 Phase 4 Tests
- [ ] Keyboard input tests (from `25state_input.test`)
- [ ] Mouse input tests (from `17state_mouse.test`)

---

### Phase 5: Polish & Testing

#### 5.1 Unicode Support (`src/unicode.rs`)
- [ ] Character width calculation (wcwidth)
- [ ] Combining character detection
- [ ] Fullwidth character table
- [ ] East Asian Ambiguous handling

#### 5.2 Test Harness (`tests/harness.rs`)
- [ ] Command parser (INIT, UTF8, PUSH, RESET, etc.)
- [ ] Hex string decoder
- [ ] Callback output capture
- [ ] Query handlers (?cursor, ?pen, ?screen_cell, etc.)
- [ ] WANTPARSER flag handling
- [ ] WANTSTATE flag handling (g, s, m, e, p, f, b)
- [ ] WANTSCREEN flag handling (a, d, D, m, c, p, b, r)

#### 5.3 VTTest Compatibility
- [ ] Port `90vttest_01-movement-1.test`
- [ ] Port `90vttest_01-movement-2.test`
- [ ] Port `90vttest_01-movement-3.test`
- [ ] Port `90vttest_01-movement-4.test`
- [ ] Port `90vttest_02-screen-1.test`
- [ ] Port `90vttest_02-screen-2.test`
- [ ] Port `90vttest_02-screen-3.test`
- [ ] Port `90vttest_02-screen-4.test`
- [ ] Port `92lp1640917.test`

#### 5.4 Documentation
- [ ] API documentation (rustdoc)
- [ ] Usage examples
- [ ] Migration guide from C libvterm

#### 5.5 Fuzzing
- [ ] Parser fuzzing with `cargo-fuzz`
- [ ] State layer fuzzing
- [ ] Screen layer fuzzing

---

## Testing Strategy

### Test File Format (from libvterm t/*.test)

The original tests use a simple DSL:
```
INIT                    # Initialize VTerm
UTF8 1                  # Set UTF-8 mode
WANTSTATE g             # Enable state callbacks (g=putglyph)
RESET                   # Reset terminal
PUSH "ABC"              # Send input bytes
  putglyph 0x41 1 0,0   # Expected callback: char, width, row, col
  putglyph 0x42 1 0,1
  putglyph 0x43 1 0,2
?cursor                 # Query cursor position
  0,3                   # Expected output
```

### Test Categories

| Series | Count | Description |
|--------|-------|-------------|
| 02 | 1 | Parser tests (escape sequences) |
| 03 | 1 | UTF-8 encoding tests |
| 10-19 | 10 | State layer: putglyph, cursor, scroll, edit, encoding, mode, resize, mouse, termprops |
| 20-29 | 10 | State layer: wrapping, tabstops, save, query, reset, dbl_wh, fallback |
| 30-32 | 3 | State layer: pen, rep, flow |
| 40 | 1 | Selection handling |
| 60-69 | 10 | Screen layer: ascii, unicode, damage, resize, pen, protect, extent, termprops, reflow, sb_clear |
| 90-92 | 6 | VTTest compatibility tests |

### Rust Test Implementation

```rust
// tests/harness.rs - Test harness implementation

pub struct TestHarness {
    vt: VTerm,
    state: Option<*mut VTermState>,
    screen: Option<*mut VTermScreen>,
    output: Vec<String>,
    want_putglyph: bool,
    want_movecursor: bool,
    want_scrollrect: bool,
    want_moverect: bool,
    want_erase: bool,
    want_settermprop: bool,
    want_screen_damage: bool,
    want_screen_damage_cells: bool,
    want_screen_scrollback: bool,
    state_pos: VTermPos,
    state_pen: StatePen,
}

impl TestHarness {
    pub fn new() -> Self { ... }
    
    pub fn execute(&mut self, command: &str) -> Vec<String> {
        match command.split_whitespace().next() {
            Some("INIT") => self.init(),
            Some("UTF8") => self.set_utf8(command),
            Some("WANTPARSER") => self.want_parser(),
            Some("WANTSTATE") => self.want_state(command),
            Some("WANTSCREEN") => self.want_screen(command),
            Some("WANTENCODING") => self.want_encoding(),
            Some("RESET") => self.reset(),
            Some("RESIZE") => self.resize(command),
            Some("PUSH") => self.push(command),
            Some("ENCIN") => self.encin(command),
            Some("INCHAR") => self.inchar(command),
            Some("INKEY") => self.inkey(command),
            Some("PASTE") => self.paste(command),
            Some("FOCUS") => self.focus(command),
            Some("MOUSEMOVE") => self.mousemove(command),
            Some("MOUSEBTN") => self.mousebtn(command),
            Some("SELECTION") => self.selection(command),
            Some("DAMAGEMERGE") => self.damagemerge(command),
            Some("DAMAGEFLUSH") => self.damageflush(),
            Some("SETDEFAULTCOL") => self.setdefaultcol(command),
            Some(q) if q.starts_with('?') => self.query(command),
            _ => vec!["?".to_string()],
        }
    }
}
```

### Test Macros

```rust
// tests/common.rs

macro_rules! vterm_test {
    ($name:ident, $($cmd:expr => $expected:expr),+ $(,)?) => {
        #[test]
        fn $name() {
            let mut h = TestHarness::new();
            $(
                let output = h.execute($cmd);
                assert_eq!(output, $expected, "Command: {}", $cmd);
            )+
        }
    };
}
```

---

## C-Compatible Type Definitions Summary

All types that cross the FFI boundary must use `#[repr(C)]`:

```rust
// Constants
pub const VTERM_VERSION_MAJOR: c_int = 0;
pub const VTERM_VERSION_MINOR: c_int = 3;
pub const VTERM_VERSION_PATCH: c_int = 3;
pub const VTERM_MAX_CHARS_PER_CELL: usize = 6;

// Basic Types
#[repr(C)] pub struct VTermPos { pub row: c_int, pub col: c_int }
#[repr(C)] pub struct VTermRect { pub start_row: c_int, pub end_row: c_int, pub start_col: c_int, pub end_col: c_int }

// Color Types
#[repr(C)] pub union VTermColor { pub type_: u8, pub rgb: VTermColorRGB, pub indexed: VTermColorIndexed }
#[repr(C)] pub struct VTermColorRGB { pub type_: u8, pub red: u8, pub green: u8, pub blue: u8 }
#[repr(C)] pub struct VTermColorIndexed { pub type_: u8, pub idx: u8 }

// Value Types
#[repr(C)] pub struct VTermStringFragment { pub str_: *const c_char, pub len: size_t, pub initial: bool, pub final_: bool }
#[repr(C)] pub union VTermValue { pub boolean: c_int, pub number: c_int, pub string: VTermStringFragment, pub color: VTermColor }

// Glyph/Line Info
#[repr(C)] pub struct VTermGlyphInfo { pub chars: *const u32, pub width: c_int, pub protected_cell: c_uint, pub dwl: c_uint, pub dhl: c_uint }
#[repr(C)] pub struct VTermLineInfo { pub doublewidth: c_uint, pub doubleheight: c_uint, pub continuation: c_uint }
#[repr(C)] pub struct VTermStateFields { pub pos: VTermPos, pub lineinfos: [*mut VTermLineInfo; 2] }

// Screen Cell
#[repr(C)] pub struct VTermScreenCellAttrs { /* bitfields */ }
#[repr(C)] pub struct VTermScreenCell { pub chars: [u32; VTERM_MAX_CHARS_PER_CELL], pub width: c_char, pub attrs: VTermScreenCellAttrs, pub fg: VTermColor, pub bg: VTermColor }

// Callbacks
#[repr(C)] pub struct VTermParserCallbacks { /* function pointers */ }
#[repr(C)] pub struct VTermStateCallbacks { /* function pointers */ }
#[repr(C)] pub struct VTermStateFallbacks { /* function pointers */ }
#[repr(C)] pub struct VTermScreenCallbacks { /* function pointers */ }
#[repr(C)] pub struct VTermSelectionCallbacks { /* function pointers */ }
#[repr(C)] pub struct VTermAllocatorFunctions { /* function pointers */ }
#[repr(C)] pub struct VTermBuilder { pub ver: c_int, pub rows: c_int, pub cols: c_int, /* ... */ }

// Enums
#[repr(C)] pub enum VTermColorType { RGB = 0x00, Indexed = 0x01, /* ... */ }
#[repr(C)] pub enum VTermValueType { Bool = 1, Int, String, Color }
#[repr(C)] pub enum VTermAttr { Bold = 1, Underline, Italic, /* ... */ }
#[repr(C)] pub enum VTermProp { CursorVisible = 1, CursorBlink, /* ... */ }
#[repr(C)] pub enum VTermDamageSize { Cell, Row, Screen, Scroll }
#[repr(C)] pub enum VTermKey { None, Enter, Tab, Backspace, /* ... */ }
#[repr(C)] pub enum VTermModifier { None = 0x00, Shift = 0x01, Alt = 0x02, Ctrl = 0x04 }
```

---

## Current Status

**Porting Progress: 0%**

The `src/lib.rs` currently contains only a placeholder function. All modules need to be implemented from scratch.

---

## Notes

### C Idioms to Rust Translations

| C Pattern | Rust Equivalent |
|-----------|-----------------|
| `void *user` callback data | Generic `T: Callbacks` or `Box<dyn Callbacks>` |
| Bitfields in structs | Use `bitflags!` crate or manual bit manipulation |
| `malloc`/`free` | `Vec`, `Box`, RAII |
| `memmove` for scrolling | `Vec::copy_within` or slice operations |
| Union types (`VTermColor`) | Rust enum (internal), `#[repr(C)]` union (FFI) |
| `#define` constants | `const` or `enum` |
| Nullable pointers | `Option<T>` |
| Function pointers in structs | `Option<extern "C" fn(...)>` for FFI |

### Performance Considerations

- Parser hot path: minimize allocations
- Screen buffer: consider `SmallVec` for chars array
- Damage tracking: batch updates efficiently
- Unicode tables: binary search (same as C)

### FFI Safety Notes

- All FFI functions must handle null pointers gracefully
- Use `Box::from_raw` / `Box::into_raw` for ownership transfer
- Callbacks must be `extern "C"` with proper calling convention
- Consider using `std::panic::catch_unwind` at FFI boundaries
