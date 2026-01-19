//! vterm-dump: Parse terminal sequences and output human-readable form
//!
//! This is a Rust port of libvterm's vterm-dump utility.

use std::env;
use std::fs::File;
use std::io::{self, Read};
use std::os::raw::{c_char, c_int, c_void};
use std::process;

use libvterm_rs::{
    CSI_ARG_MISSING, VTerm, VTermParserCallbacks, VTermStringFragment, csi_arg, csi_arg_has_more,
};

/// Special sequence delimiters
struct SpecialDelimiters {
    begin: &'static str,
    end: &'static str,
}

impl SpecialDelimiters {
    fn plain() -> Self {
        Self {
            begin: "{",
            end: "}",
        }
    }

    fn color() -> Self {
        Self {
            begin: "\x1b[7m{",
            end: "}\x1b[m",
        }
    }
}

/// C0 control code names
const NAME_C0: [&str; 32] = [
    "NUL", "SOH", "STX", "ETX", "EOT", "ENQ", "ACK", "BEL", "BS", "HT", "LF", "VT", "FF", "CR",
    "LS0", "LS1", "DLE", "DC1", "DC2", "DC3", "DC4", "NAK", "SYN", "ETB", "CAN", "EM", "SUB",
    "ESC", "FS", "GS", "RS", "US",
];

/// C1 control code names (some are None)
const NAME_C1: [Option<&str>; 32] = [
    None,
    None,
    Some("BPH"),
    Some("NBH"),
    None,
    Some("NEL"),
    Some("SSA"),
    Some("ESA"),
    Some("HTS"),
    Some("HTJ"),
    Some("VTS"),
    Some("PLD"),
    Some("PLU"),
    Some("RI"),
    Some("SS2"),
    Some("SS3"),
    Some("DCS"),
    Some("PU1"),
    Some("PU2"),
    Some("STS"),
    Some("CCH"),
    Some("MW"),
    Some("SPA"),
    Some("EPA"),
    Some("SOS"),
    None,
    Some("SCI"),
    Some("CSI"),
    Some("ST"),
    Some("OSC"),
    Some("PM"),
    Some("APC"),
];

/// CSI command names (plain, no leader/intermed)
const NAME_CSI_PLAIN: [Option<&str>; 48] = [
    Some("ICH"),
    Some("CUU"),
    Some("CUD"),
    Some("CUF"),
    Some("CUB"),
    Some("CNL"),
    Some("CPL"),
    Some("CHA"),
    Some("CUP"),
    Some("CHT"),
    Some("ED"),
    Some("EL"),
    Some("IL"),
    Some("DL"),
    Some("EF"),
    Some("EA"),
    Some("DCH"),
    Some("SSE"),
    Some("CPR"),
    Some("SU"),
    Some("SD"),
    Some("NP"),
    Some("PP"),
    Some("CTC"),
    Some("ECH"),
    Some("CVT"),
    Some("CBT"),
    Some("SRS"),
    Some("PTX"),
    Some("SDS"),
    Some("SIMD"),
    None,
    Some("HPA"),
    Some("HPR"),
    Some("REP"),
    Some("DA"),
    Some("VPA"),
    Some("VPR"),
    Some("HVP"),
    Some("TBC"),
    Some("SM"),
    Some("MC"),
    Some("HPB"),
    Some("VPB"),
    Some("RM"),
    Some("SGR"),
    Some("DSR"),
    Some("DAQ"),
];

/// CSI commands that should be followed by newline
const NEWLINE_CSI_PLAIN: [bool; 48] = [
    false, true, true, false, false, true, true, false, true, false, false, false, false, false,
    false, false, false, false, false, false, false, false, false, false, false, true, false,
    false, false, false, false, false, false, false, false, false, true, true, true, false, false,
    false, false, false, true, false, false, false,
];

/// User data passed to callbacks
struct CallbackData {
    delimiters: SpecialDelimiters,
}

/// Text callback - output printable text
unsafe extern "C" fn parser_text(bytes: *const c_char, len: usize, _user: *mut c_void) -> c_int {
    let slice = unsafe { std::slice::from_raw_parts(bytes as *const u8, len) };

    let mut i = 0;
    while i < len {
        let b = slice[i];
        if b < 0x20 {
            // C0
            break;
        } else if b < 0x80 {
            // ASCII
            i += 1;
        } else if b < 0xa0 {
            // C1
            break;
        } else if b < 0xc0 {
            // UTF-8 continuation
            break;
        } else if b < 0xe0 {
            // UTF-8 2-byte
            if len < i + 2 {
                break;
            }
            i += 2;
        } else if b < 0xf0 {
            // UTF-8 3-byte
            if len < i + 3 {
                break;
            }
            i += 3;
        } else if b < 0xf8 {
            // UTF-8 4-byte
            if len < i + 4 {
                break;
            }
            i += 4;
        } else {
            // Invalid
            break;
        }
    }

    if i > 0 {
        let text = String::from_utf8_lossy(&slice[..i]);
        print!("{}", text);
    }

    i as c_int
}

/// Control character callback
unsafe extern "C" fn parser_control(control: u8, user: *mut c_void) -> c_int {
    let data = unsafe { &*(user as *const CallbackData) };

    if control < 0x20 {
        print!(
            "{}{}{}",
            data.delimiters.begin, NAME_C0[control as usize], data.delimiters.end
        );
    } else if control == 0x7f {
        print!("{}DEL{}", data.delimiters.begin, data.delimiters.end);
    } else if control >= 0x80 && control < 0xa0 {
        if let Some(name) = NAME_C1[(control - 0x80) as usize] {
            print!("{}{}{}", data.delimiters.begin, name, data.delimiters.end);
        } else {
            print!(
                "{}CONTROL 0x{:02x}{}",
                data.delimiters.begin, control, data.delimiters.end
            );
        }
    } else {
        print!(
            "{}CONTROL 0x{:02x}{}",
            data.delimiters.begin, control, data.delimiters.end
        );
    }

    if control == 0x0a {
        println!();
    }

    1
}

/// Escape sequence callback
unsafe extern "C" fn parser_escape(bytes: *const c_char, len: usize, user: *mut c_void) -> c_int {
    let data = unsafe { &*(user as *const CallbackData) };
    let slice = unsafe { std::slice::from_raw_parts(bytes as *const u8, len) };

    let actual_len = if !slice.is_empty() && slice[0] >= 0x20 && slice[0] < 0x30 {
        if len < 2 {
            return -1;
        }
        2
    } else {
        1
    };

    let text = String::from_utf8_lossy(&slice[..actual_len]);
    print!(
        "{}ESC {}{}",
        data.delimiters.begin, text, data.delimiters.end
    );

    actual_len as c_int
}

/// CSI sequence callback
unsafe extern "C" fn parser_csi(
    leader: *const c_char,
    args: *const i64,
    argcount: c_int,
    intermed: *const c_char,
    command: c_char,
    user: *mut c_void,
) -> c_int {
    let data = unsafe { &*(user as *const CallbackData) };

    let leader_str = if leader.is_null() {
        None
    } else {
        let mut len = 0;
        unsafe {
            while *leader.add(len) != 0 {
                len += 1;
            }
        }
        if len > 0 {
            let slice = unsafe { std::slice::from_raw_parts(leader as *const u8, len) };
            Some(String::from_utf8_lossy(slice).to_string())
        } else {
            None
        }
    };

    let intermed_str = if intermed.is_null() {
        None
    } else {
        let mut len = 0;
        unsafe {
            while *intermed.add(len) != 0 {
                len += 1;
            }
        }
        if len > 0 {
            let slice = unsafe { std::slice::from_raw_parts(intermed as *const u8, len) };
            Some(String::from_utf8_lossy(slice).to_string())
        } else {
            None
        }
    };

    let command_byte = command as u8;

    // Try to find a named command
    let mut name: Option<&str> = None;
    let mut use_leader = true;

    if leader_str.is_none() && intermed_str.is_none() && command_byte < 0x70 {
        let idx = (command_byte - 0x40) as usize;
        if idx < NAME_CSI_PLAIN.len() {
            name = NAME_CSI_PLAIN[idx];
        }
    } else if leader_str.as_deref() == Some("?") && intermed_str.is_none() {
        // DEC private modes
        match command_byte {
            b'h' => {
                name = Some("DECSM");
                use_leader = false;
            }
            b'l' => {
                name = Some("DECRM");
                use_leader = false;
            }
            _ => {}
        }
    }

    // Print newline before certain commands
    if leader_str.is_none() && intermed_str.is_none() && command_byte < 0x70 {
        let idx = (command_byte - 0x40) as usize;
        if idx < NEWLINE_CSI_PLAIN.len() && NEWLINE_CSI_PLAIN[idx] {
            println!();
        }
    }

    // Print the sequence
    if let Some(n) = name {
        print!("{}{}", data.delimiters.begin, n);
    } else {
        print!("{}CSI", data.delimiters.begin);
    }

    if use_leader {
        if let Some(ref l) = leader_str {
            print!(" {}", l);
        }
    }

    // Print arguments
    let args_slice = unsafe { std::slice::from_raw_parts(args, argcount as usize) };
    let mut i = 0;
    while i < args_slice.len() {
        if i == 0 {
            print!(" ");
        } else {
            print!(",");
        }

        let arg = args_slice[i];
        if arg == CSI_ARG_MISSING {
            print!("*");
        } else {
            // Handle subparameters (colon-separated)
            while csi_arg_has_more(args_slice[i]) {
                print!("{}+", csi_arg(args_slice[i]));
                i += 1;
            }
            print!("{}", csi_arg(args_slice[i]));
        }
        i += 1;
    }

    if let Some(ref im) = intermed_str {
        print!(" {}", im);
    }

    if name.is_some() {
        print!("{}", data.delimiters.end);
    } else {
        print!(" {}{}", command_byte as char, data.delimiters.end);
    }

    1
}

/// OSC sequence callback
unsafe extern "C" fn parser_osc(
    command: c_int,
    frag: VTermStringFragment,
    user: *mut c_void,
) -> c_int {
    let data = unsafe { &*(user as *const CallbackData) };

    if frag.initial {
        if command == -1 {
            print!("{}OSC ", data.delimiters.begin);
        } else {
            print!("{}OSC {};", data.delimiters.begin, command);
        }
    }

    let slice = unsafe { std::slice::from_raw_parts(frag.str_ as *const u8, frag.len) };
    let text = String::from_utf8_lossy(slice);
    print!("{}", text);

    if frag.final_ {
        print!("{}", data.delimiters.end);
    }

    1
}

/// DCS sequence callback
unsafe extern "C" fn parser_dcs(
    command: *const c_char,
    commandlen: usize,
    frag: VTermStringFragment,
    user: *mut c_void,
) -> c_int {
    let data = unsafe { &*(user as *const CallbackData) };

    if frag.initial {
        let cmd_slice = unsafe { std::slice::from_raw_parts(command as *const u8, commandlen) };
        let cmd_text = String::from_utf8_lossy(cmd_slice);
        print!("{}DCS {}", data.delimiters.begin, cmd_text);
    }

    let slice = unsafe { std::slice::from_raw_parts(frag.str_ as *const u8, frag.len) };
    let text = String::from_utf8_lossy(slice);
    print!("{}", text);

    if frag.final_ {
        print!("{}", data.delimiters.end);
    }

    1
}

fn print_usage(program: &str) {
    eprintln!("Usage: {} [-c] [file]", program);
    eprintln!();
    eprintln!("Parse terminal sequences and output human-readable form.");
    eprintln!();
    eprintln!("Options:");
    eprintln!("  -c    Use color output (inverse video for special sequences)");
    eprintln!();
    eprintln!("If no file is specified, reads from stdin.");
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let program = &args[0];

    let mut use_color = atty::is(atty::Stream::Stdout);
    let mut file_arg: Option<&str> = None;

    let mut i = 1;
    while i < args.len() {
        let arg = &args[i];
        if arg == "-c" {
            use_color = true;
        } else if arg == "-h" || arg == "--help" {
            print_usage(program);
            return;
        } else if arg == "-" || !arg.starts_with('-') {
            file_arg = Some(arg);
        } else {
            eprintln!("Unknown option: {}", arg);
            print_usage(program);
            process::exit(1);
        }
        i += 1;
    }

    // Open input
    let mut input: Box<dyn Read> = match file_arg {
        None | Some("-") => Box::new(io::stdin()),
        Some(path) => match File::open(path) {
            Ok(f) => Box::new(f),
            Err(e) => {
                eprintln!("Cannot open {} - {}", path, e);
                process::exit(1);
            }
        },
    };

    // Set up delimiters
    let delimiters = if use_color {
        SpecialDelimiters::color()
    } else {
        SpecialDelimiters::plain()
    };

    let mut callback_data = CallbackData { delimiters };

    // Create VTerm (size doesn't matter for parser)
    let mut vt = VTerm::new(25, 80);
    vt.set_utf8(true);

    // Set up callbacks
    let callbacks = VTermParserCallbacks {
        text: Some(parser_text),
        control: Some(parser_control),
        escape: Some(parser_escape),
        csi: Some(parser_csi),
        osc: Some(parser_osc),
        dcs: Some(parser_dcs),
        ..Default::default()
    };

    vt.parser_set_callbacks(&callbacks, &mut callback_data as *mut _ as *mut c_void);
    vt.parser_set_emit_nul(true);

    // Process input
    let mut buffer = [0u8; 1024];
    loop {
        match input.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => {
                vt.input_write(&buffer[..n]);
            }
            Err(e) => {
                eprintln!("Read error: {}", e);
                process::exit(1);
            }
        }
    }

    println!();
}
