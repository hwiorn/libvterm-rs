//! unterm: Interpret terminal sequences and output final screen state
//!
//! This is a Rust port of libvterm's unterm utility.

use std::env;
use std::fs::File;
use std::io::{self, Read};
use std::os::raw::{c_int, c_void};
use std::process;

use libvterm_rs::{
    VTerm, VTermColor, VTermPos, VTermScreen, VTermScreenCallbacks, VTermScreenCell,
    vterm_obtain_screen, vterm_obtain_state, vterm_screen_get_cell, vterm_screen_reset,
    vterm_screen_set_callbacks, vterm_state_get_default_colors,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutputFormat {
    Plain,
    Sgr,
}

struct GlobalState {
    vt: *mut VTerm,
    rows: i32,
    cols: i32,
    format: OutputFormat,
}

fn fill_utf8(codepoint: u32, buf: &mut [u8]) -> usize {
    if codepoint < 0x80 {
        buf[0] = codepoint as u8;
        1
    } else if codepoint < 0x800 {
        buf[0] = (0xC0 | (codepoint >> 6)) as u8;
        buf[1] = (0x80 | (codepoint & 0x3F)) as u8;
        2
    } else if codepoint < 0x10000 {
        buf[0] = (0xE0 | (codepoint >> 12)) as u8;
        buf[1] = (0x80 | ((codepoint >> 6) & 0x3F)) as u8;
        buf[2] = (0x80 | (codepoint & 0x3F)) as u8;
        3
    } else {
        buf[0] = (0xF0 | (codepoint >> 18)) as u8;
        buf[1] = (0x80 | ((codepoint >> 12) & 0x3F)) as u8;
        buf[2] = (0x80 | ((codepoint >> 6) & 0x3F)) as u8;
        buf[3] = (0x80 | (codepoint & 0x3F)) as u8;
        4
    }
}

fn dump_cell_color(col: &VTermColor, sgr: &mut Vec<i32>, fg: bool) {
    if fg && col.is_default_fg() {
        sgr.push(39);
        return;
    }
    if !fg && col.is_default_bg() {
        sgr.push(49);
        return;
    }

    if col.is_indexed() {
        let idx = unsafe { col.indexed.idx };
        if idx < 8 {
            sgr.push((idx as i32) + if fg { 30 } else { 40 });
        } else if idx < 16 {
            sgr.push((idx as i32) - 8 + if fg { 90 } else { 100 });
        } else {
            sgr.push(if fg { 38 } else { 48 });
            sgr.push(5);
            sgr.push(idx as i32);
        }
    } else if col.is_rgb() {
        let (r, g, b) = unsafe { (col.rgb.red, col.rgb.green, col.rgb.blue) };
        sgr.push(if fg { 38 } else { 48 });
        sgr.push(2);
        sgr.push(r as i32);
        sgr.push(g as i32);
        sgr.push(b as i32);
    }
}

fn dump_cell(cell: &VTermScreenCell, prevcell: &VTermScreenCell, format: OutputFormat) {
    if format == OutputFormat::Sgr {
        let mut sgr: Vec<i32> = Vec::new();

        if !prevcell.attrs.bold() && cell.attrs.bold() {
            sgr.push(1);
        }
        if prevcell.attrs.bold() && !cell.attrs.bold() {
            sgr.push(22);
        }

        if prevcell.attrs.underline() == 0 && cell.attrs.underline() != 0 {
            sgr.push(4);
        }
        if prevcell.attrs.underline() != 0 && cell.attrs.underline() == 0 {
            sgr.push(24);
        }

        if !prevcell.attrs.italic() && cell.attrs.italic() {
            sgr.push(3);
        }
        if prevcell.attrs.italic() && !cell.attrs.italic() {
            sgr.push(23);
        }

        if !prevcell.attrs.blink() && cell.attrs.blink() {
            sgr.push(5);
        }
        if prevcell.attrs.blink() && !cell.attrs.blink() {
            sgr.push(25);
        }

        if !prevcell.attrs.reverse() && cell.attrs.reverse() {
            sgr.push(7);
        }
        if prevcell.attrs.reverse() && !cell.attrs.reverse() {
            sgr.push(27);
        }

        if !prevcell.attrs.conceal() && cell.attrs.conceal() {
            sgr.push(8);
        }
        if prevcell.attrs.conceal() && !cell.attrs.conceal() {
            sgr.push(28);
        }

        if !prevcell.attrs.strike() && cell.attrs.strike() {
            sgr.push(9);
        }
        if prevcell.attrs.strike() && !cell.attrs.strike() {
            sgr.push(29);
        }

        if prevcell.attrs.font() == 0 && cell.attrs.font() != 0 {
            sgr.push(10 + cell.attrs.font() as i32);
        }
        if prevcell.attrs.font() != 0 && cell.attrs.font() == 0 {
            sgr.push(10);
        }

        if !prevcell.fg.is_equal(&cell.fg) {
            dump_cell_color(&cell.fg, &mut sgr, true);
        }

        if !prevcell.bg.is_equal(&cell.bg) {
            dump_cell_color(&cell.bg, &mut sgr, false);
        }

        if !sgr.is_empty() {
            print!("\x1b[");
            for (i, &code) in sgr.iter().enumerate() {
                if i > 0 {
                    print!(";");
                }
                print!("{}", code);
            }
            print!("m");
        }
    }

    for i in 0..6 {
        let ch = cell.chars[i];
        if ch == 0 {
            break;
        }
        let mut bytes = [0u8; 6];
        let len = fill_utf8(ch, &mut bytes);
        let s = std::str::from_utf8(&bytes[..len]).unwrap_or("");
        print!("{}", s);
    }
}

fn dump_eol(prevcell: &VTermScreenCell, format: OutputFormat) {
    if format == OutputFormat::Sgr
        && (prevcell.attrs.bold()
            || prevcell.attrs.underline() != 0
            || prevcell.attrs.italic()
            || prevcell.attrs.blink()
            || prevcell.attrs.reverse()
            || prevcell.attrs.strike()
            || prevcell.attrs.conceal()
            || prevcell.attrs.font() != 0)
    {
        print!("\x1b[m");
    }
    println!();
}

fn dump_row(vt: *mut VTerm, vts: *mut VTermScreen, row: i32, cols: i32, format: OutputFormat) {
    let mut pos = VTermPos { row, col: 0 };
    let mut prevcell = VTermScreenCell::default();

    let state = vterm_obtain_state(vt);
    if !state.is_null() {
        vterm_state_get_default_colors(state, &mut prevcell.fg, &mut prevcell.bg);
    }

    while pos.col < cols {
        let mut cell = VTermScreenCell::default();
        vterm_screen_get_cell(vts, pos, &mut cell);

        dump_cell(&cell, &prevcell, format);

        pos.col += cell.width as i32;
        if pos.col == 0 {
            pos.col = 1; // Prevent infinite loop
        }
        prevcell = cell;
    }

    dump_eol(&prevcell, format);
}

unsafe extern "C" fn screen_sb_pushline(
    cols: c_int,
    cells: *const VTermScreenCell,
    user: *mut c_void,
) -> c_int {
    unsafe {
        let state = &*(user as *const GlobalState);
        let cells_slice = std::slice::from_raw_parts(cells, cols as usize);

        let mut prevcell = VTermScreenCell::default();
        let vt_state = vterm_obtain_state(state.vt);
        if !vt_state.is_null() {
            vterm_state_get_default_colors(vt_state, &mut prevcell.fg, &mut prevcell.bg);
        }

        for cell in cells_slice {
            dump_cell(cell, &prevcell, state.format);
            prevcell = cell.clone();
        }

        dump_eol(&prevcell, state.format);
        1
    }
}

unsafe extern "C" fn screen_resize(new_rows: c_int, new_cols: c_int, user: *mut c_void) -> c_int {
    unsafe {
        let state = &mut *(user as *mut GlobalState);
        state.rows = new_rows;
        state.cols = new_cols;
        1
    }
}

fn print_usage(program: &str) {
    eprintln!("Usage: {} [-f FORMAT] [-l LINES] [-c COLS] FILE", program);
    eprintln!();
    eprintln!("Interpret terminal sequences and output final screen state.");
    eprintln!();
    eprintln!("Options:");
    eprintln!("  -f FORMAT  Output format: 'plain' (default) or 'sgr'");
    eprintln!("  -l LINES   Number of terminal lines (default: 25)");
    eprintln!("  -c COLS    Number of terminal columns (default: 80)");
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let program = &args[0];

    let mut rows = 25;
    let mut cols = 80;
    let mut format = OutputFormat::Plain;
    let mut file_arg: Option<&str> = None;

    let mut i = 1;
    while i < args.len() {
        let arg = &args[i];
        if arg == "-f" {
            i += 1;
            if i >= args.len() {
                eprintln!("Missing argument for -f");
                process::exit(1);
            }
            match args[i].as_str() {
                "plain" => format = OutputFormat::Plain,
                "sgr" => format = OutputFormat::Sgr,
                other => {
                    eprintln!("Unrecognised format '{}'", other);
                    process::exit(1);
                }
            }
        } else if arg == "-l" {
            i += 1;
            if i >= args.len() {
                eprintln!("Missing argument for -l");
                process::exit(1);
            }
            rows = args[i].parse().unwrap_or(25);
            if rows == 0 {
                rows = 25;
            }
        } else if arg == "-c" {
            i += 1;
            if i >= args.len() {
                eprintln!("Missing argument for -c");
                process::exit(1);
            }
            cols = args[i].parse().unwrap_or(80);
            if cols == 0 {
                cols = 80;
            }
        } else if arg == "-h" || arg == "--help" {
            print_usage(program);
            return;
        } else if !arg.starts_with('-') {
            file_arg = Some(arg);
        } else {
            eprintln!("Unknown option: {}", arg);
            print_usage(program);
            process::exit(1);
        }
        i += 1;
    }

    let file_path = match file_arg {
        Some(f) => f,
        None => {
            eprintln!("Missing file argument");
            print_usage(program);
            process::exit(1);
        }
    };

    let mut input: Box<dyn Read> = if file_path == "-" {
        Box::new(io::stdin())
    } else {
        match File::open(file_path) {
            Ok(f) => Box::new(f),
            Err(e) => {
                eprintln!("Cannot open {} - {}", file_path, e);
                process::exit(1);
            }
        }
    };

    let mut vt = VTerm::new(rows, cols);
    vt.set_utf8(true);

    let vt_ptr = Box::into_raw(vt);

    let vts = vterm_obtain_screen(vt_ptr);
    if vts.is_null() {
        eprintln!("Failed to obtain screen");
        process::exit(1);
    }

    let mut global_state = GlobalState {
        vt: vt_ptr,
        rows,
        cols,
        format,
    };

    let callbacks = VTermScreenCallbacks {
        sb_pushline: Some(screen_sb_pushline),
        resize: Some(screen_resize),
        ..Default::default()
    };

    vterm_screen_set_callbacks(vts, &callbacks, &mut global_state as *mut _ as *mut c_void);
    vterm_screen_reset(vts, 1);

    let mut buffer = [0u8; 1024];
    loop {
        match input.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => unsafe {
                (*vt_ptr).input_write(&buffer[..n]);
            },
            Err(e) => {
                eprintln!("Read error: {}", e);
                process::exit(1);
            }
        }
    }

    for row in 0..global_state.rows {
        dump_row(vt_ptr, vts, row, global_state.cols, global_state.format);
    }

    unsafe {
        drop(Box::from_raw(vt_ptr));
    }
}
