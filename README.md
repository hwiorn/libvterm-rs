# libvterm-rs

A Rust port of [libvterm](https://www.leonerd.org.uk/code/libvterm/) 0.3.3, providing terminal emulation functionality with C FFI compatibility.

## Overview

libvterm-rs is a complete Rust implementation of the libvterm terminal emulation library. It provides:

- **Parser Layer**: ANSI/VT escape sequence state machine
- **State Layer**: Terminal state management (cursor, modes, colors, attributes)
- **Screen Layer**: Cell buffer with damage tracking and scrollback support
- **Input Layer**: Keyboard and mouse input to escape sequence generation

## Features

- Full VT100/VT220/xterm escape sequence support
- UTF-8 encoding with proper error handling
- 256-color and RGB color support
- Altscreen buffer support
- Mouse tracking (X10, UTF-8, SGR, RXVT protocols)
- Protected cell handling (DECSCA)
- Double width/height line support
- Reflow support for terminal resize
- C FFI compatibility via `#[repr(C)]` types

## Installation

Add to your `Cargo.toml`:

```toml
[dependencies]
libvterm-rs = { path = "path/to/libvterm-rs" }
```

## Usage

### Basic Example

```rust
use libvterm_rs::{VTerm, vterm_obtain_screen, vterm_screen_reset};

fn main() {
    // Create a 25x80 terminal
    let mut vt = VTerm::new(25, 80);
    vt.set_utf8(true);

    // Get the screen layer
    let screen = vterm_obtain_screen(vt.as_mut_ptr());
    vterm_screen_reset(screen, 1);

    // Process input
    vt.input_write(b"Hello, World!\r\n");
    vt.input_write(b"\x1b[1;31mRed text\x1b[0m");
}
```

### Reading Screen Content

```rust
use libvterm_rs::{
    VTerm, VTermPos, VTermRect, VTermScreenCell,
    vterm_obtain_screen, vterm_screen_get_cell, vterm_screen_get_text,
};

fn read_screen(vt: &mut VTerm) {
    let screen = vterm_obtain_screen(vt.as_mut_ptr());

    // Read a single cell
    let mut cell = VTermScreenCell::default();
    let pos = VTermPos { row: 0, col: 0 };
    vterm_screen_get_cell(screen, pos, &mut cell);
    println!("Character: {}", char::from_u32(cell.chars[0]).unwrap_or(' '));

    // Read a row of text
    let rect = VTermRect {
        start_row: 0,
        end_row: 1,
        start_col: 0,
        end_col: 80,
    };
    let mut buf = vec![0u8; 256];
    let len = vterm_screen_get_text(screen, buf.as_mut_ptr() as *mut i8, buf.len(), rect);
    let text = String::from_utf8_lossy(&buf[..len]);
    println!("Row 0: {}", text);
}
```

### Handling Keyboard Input

```rust
use libvterm_rs::{VTerm, VTermKey, VTermModifier, vterm_keyboard_key, vterm_keyboard_unichar};

fn send_input(vt: &mut VTerm) {
    // Send a regular character
    vterm_keyboard_unichar(vt.as_mut_ptr(), 'A' as u32, VTermModifier::NONE);

    // Send Ctrl+C
    vterm_keyboard_unichar(vt.as_mut_ptr(), 'c' as u32, VTermModifier::CTRL);

    // Send arrow key
    vterm_keyboard_key(vt.as_mut_ptr(), VTermKey::Up, VTermModifier::NONE);

    // Send Shift+F1
    vterm_keyboard_key(vt.as_mut_ptr(), VTermKey::Function(1), VTermModifier::SHIFT);
}
```

## Architecture

```
┌─────────────────────────────────────────────────────────────┐
│                        VTerm (Core)                         │
│  - Terminal dimensions (rows, cols)                         │
│  - Mode flags (utf8, ctrl8bit)                              │
│  - Output buffer management                                 │
├─────────────────────────────────────────────────────────────┤
│                     Parser Layer                            │
│  - State machine (NORMAL, CSI, OSC, DCS, APC, PM, SOS)     │
│  - Escape sequence parsing                                  │
│  - Callbacks for text, control, escape, csi, osc, dcs      │
├─────────────────────────────────────────────────────────────┤
│                     State Layer                             │
│  - Cursor position & movement                               │
│  - Scroll regions                                           │
│  - Tab stops                                                │
│  - Mode flags (autowrap, origin, insert, etc.)             │
│  - Pen attributes (colors, bold, italic, etc.)             │
├─────────────────────────────────────────────────────────────┤
│                    Screen Layer                             │
│  - Cell buffer (primary + altscreen)                        │
│  - Damage tracking                                          │
│  - Scrollback buffer integration                            │
└─────────────────────────────────────────────────────────────┘
```

## Supported Escape Sequences

### Cursor Movement
- CUU, CUD, CUF, CUB (cursor up/down/forward/back)
- CUP, HVP (cursor position)
- CNL, CPL (cursor next/previous line)
- CHA, VPA (cursor horizontal/vertical absolute)
- DECSC, DECRC (save/restore cursor)

### Editing
- ICH, DCH (insert/delete character)
- IL, DL (insert/delete line)
- ED, EL (erase display/line)
- ECH (erase character)

### Modes
- IRM (insert/replace mode)
- DECAWM (autowrap mode)
- DECOM (origin mode)
- DECCKM (cursor key mode)
- DECSCNM (screen mode)

### Graphics
- SGR (select graphic rendition)
- 256-color and RGB color support
- Bold, italic, underline, blink, reverse, strikethrough

### Other
- DECSTBM, DECSLRM (scroll regions)
- DECALN (screen alignment test)
- DECDHL, DECDWL, DECSWL (double width/height)
- Mouse tracking modes

## Testing

Run the test suite:

```bash
cargo test
```

Test coverage: **295 tests** (6 ignored for unimplemented features)

| Category | Tests |
|----------|-------|
| Unit tests | 134 |
| Parser tests | 46 |
| Encoding tests | 15 |
| Screen tests | 47 |
| State tests | 53 |

## Binary Tools

### unterm

Convert terminal output to plain text:

```bash
cargo run --bin unterm < terminal_output.txt
```

### vterm-dump

Debug terminal escape sequences:

```bash
cargo run --bin vterm_dump < input.txt
```

## C FFI

All public types use `#[repr(C)]` for C compatibility. Example C usage:

```c
#include "vterm.h"

VTerm *vt = vterm_new(25, 80);
vterm_set_utf8(vt, 1);

VTermScreen *screen = vterm_obtain_screen(vt);
vterm_screen_reset(screen, 1);

vterm_input_write(vt, "Hello", 5);

vterm_free(vt);
```

## License

This project is a port of libvterm, which is licensed under the MIT license.

## References

- [Original libvterm](https://www.leonerd.org.uk/code/libvterm/)
- [VT100 User Guide](https://vt100.net/docs/vt100-ug/)
- [XTerm Control Sequences](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html)
