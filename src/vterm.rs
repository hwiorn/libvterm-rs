//! Core VTerm structure and related types
//!
//! This module contains the main VTerm struct and its associated types for
//! terminal emulation.

// FFI functions intentionally dereference raw pointers without being marked unsafe
// to match the C API. Callers are responsible for passing valid pointers.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::os::raw::{c_char, c_int, c_void};
use std::ptr;

use crate::types::{VTERM_VERSION_MAJOR, VTERM_VERSION_MINOR, VTermStringFragment};

// ============================================================================
// Constants
// ============================================================================

/// Maximum intermediate characters in escape sequences
pub const INTERMED_MAX: usize = 16;
/// Maximum CSI arguments
pub const CSI_ARGS_MAX: usize = 32;
/// Larger than any argument with a meaning, and small enough to calculate with.
pub const CSI_ARG_LIMIT: i64 = 1_000_000;
/// Maximum CSI leader characters
pub const CSI_LEADER_MAX: usize = 16;

/// Default output buffer size
pub const DEFAULT_OUTBUFFER_LEN: usize = 4096;
/// Default temporary buffer size
pub const DEFAULT_TMPBUFFER_LEN: usize = 4096;

/// CSI argument flag indicating more subparameters follow
pub const CSI_ARG_FLAG_MORE: u32 = 1 << 31;
/// Mask to extract CSI argument value
pub const CSI_ARG_MASK: u32 = !(1 << 31);
/// Value indicating a missing CSI argument
pub const CSI_ARG_MISSING: i64 = (1i64 << 31) - 1;

// ============================================================================
// Parser State
// ============================================================================

/// Parser state machine states
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VTermParserState {
    #[default]
    Normal,
    CsiLeader,
    CsiArgs,
    CsiIntermed,
    DcsCommand,
    // String states (below here)
    OscCommand,
    Osc,
    Dcs,
    Apc,
    Pm,
    Sos,
}

impl VTermParserState {
    /// Check if this is a string state
    #[inline]
    pub fn is_string_state(&self) -> bool {
        matches!(
            self,
            VTermParserState::OscCommand
                | VTermParserState::Osc
                | VTermParserState::Dcs
                | VTermParserState::Apc
                | VTermParserState::Pm
                | VTermParserState::Sos
        )
    }
}

// ============================================================================
// Parser Callbacks
// ============================================================================

/// Parser callbacks for handling parsed escape sequences
#[repr(C)]
#[derive(Default)]
pub struct VTermParserCallbacks {
    pub text: Option<unsafe extern "C" fn(*const c_char, usize, *mut c_void) -> c_int>,
    pub control: Option<unsafe extern "C" fn(u8, *mut c_void) -> c_int>,
    pub escape: Option<unsafe extern "C" fn(*const c_char, usize, *mut c_void) -> c_int>,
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
    pub resize: Option<unsafe extern "C" fn(c_int, c_int, *mut c_void) -> c_int>,
}

// ============================================================================
// Allocator Functions
// ============================================================================

/// Allocator function type for malloc
pub type VTermAllocatorMalloc =
    unsafe extern "C" fn(size: usize, allocdata: *mut c_void) -> *mut c_void;
/// Allocator function type for free
pub type VTermAllocatorFree = unsafe extern "C" fn(ptr: *mut c_void, allocdata: *mut c_void);

/// Custom allocator functions for VTerm
#[repr(C)]
pub struct VTermAllocatorFunctions {
    pub malloc: Option<VTermAllocatorMalloc>,
    pub free: Option<VTermAllocatorFree>,
}

impl Default for VTermAllocatorFunctions {
    fn default() -> Self {
        Self {
            malloc: Some(default_malloc),
            free: Some(default_free),
        }
    }
}

/// Default malloc implementation
unsafe extern "C" fn default_malloc(size: usize, _allocdata: *mut c_void) -> *mut c_void {
    let layout = std::alloc::Layout::from_size_align(size, 8).unwrap();
    let ptr = unsafe { std::alloc::alloc_zeroed(layout) };
    ptr as *mut c_void
}

/// Default free implementation
unsafe extern "C" fn default_free(ptr: *mut c_void, _allocdata: *mut c_void) {
    if !ptr.is_null() {
        // Note: We can't properly free without knowing the size.
        // In practice, Rust's Box/Vec handle this properly.
        // This is mainly for C FFI compatibility.
    }
}

// ============================================================================
// Output Callback
// ============================================================================

/// Output callback function type
pub type VTermOutputCallback =
    unsafe extern "C" fn(s: *const c_char, len: usize, user: *mut c_void);

// ============================================================================
// VTerm Builder
// ============================================================================

/// Builder for creating VTerm instances with custom configuration
#[repr(C)]
pub struct VTermBuilder {
    /// Currently unused, reserved for ABI version
    pub ver: c_int,
    /// Number of rows
    pub rows: c_int,
    /// Number of columns
    pub cols: c_int,
    /// Custom allocator functions (optional)
    pub allocator: *const VTermAllocatorFunctions,
    /// Custom allocator data (optional)
    pub allocdata: *mut c_void,
    /// Output buffer size (default: 4096)
    pub outbuffer_len: usize,
    /// Temporary buffer size (default: 4096)
    pub tmpbuffer_len: usize,
}

impl Default for VTermBuilder {
    fn default() -> Self {
        Self {
            ver: 0,
            rows: 24,
            cols: 80,
            allocator: ptr::null(),
            allocdata: ptr::null_mut(),
            outbuffer_len: 0,
            tmpbuffer_len: 0,
        }
    }
}

// ============================================================================
// CSI State
// ============================================================================

/// CSI (Control Sequence Introducer) parsing state
#[derive(Debug, Clone)]
pub struct CsiState {
    pub(crate) leaderlen: c_int,
    pub(crate) leader: [c_char; CSI_LEADER_MAX],
    pub(crate) argi: c_int,
    pub(crate) args: [i64; CSI_ARGS_MAX],
}

impl Default for CsiState {
    fn default() -> Self {
        Self {
            leaderlen: 0,
            leader: [0; CSI_LEADER_MAX],
            argi: 0,
            args: [CSI_ARG_MISSING; CSI_ARGS_MAX],
        }
    }
}

// ============================================================================
// OSC State
// ============================================================================

/// OSC (Operating System Command) parsing state
#[derive(Debug, Clone, Default)]
pub struct OscState {
    pub(crate) command: c_int,
}

// ============================================================================
// DCS State
// ============================================================================

/// DCS (Device Control String) parsing state
#[derive(Debug, Clone)]
pub struct DcsState {
    pub(crate) commandlen: c_int,
    pub(crate) command: [c_char; CSI_LEADER_MAX],
}

impl Default for DcsState {
    fn default() -> Self {
        Self {
            commandlen: 0,
            command: [0; CSI_LEADER_MAX],
        }
    }
}

// ============================================================================
// Parser
// ============================================================================

/// Internal parser state
#[derive(Debug, Clone)]
pub struct Parser {
    pub(crate) state: VTermParserState,
    pub(crate) in_esc: bool,
    pub(crate) intermedlen: c_int,
    pub(crate) intermed: [c_char; INTERMED_MAX],
    pub(crate) csi: CsiState,
    pub(crate) osc: OscState,
    pub(crate) dcs: DcsState,
    pub(crate) callbacks: *const VTermParserCallbacks,
    pub(crate) cbdata: *mut c_void,
    pub(crate) string_initial: bool,
    pub(crate) emit_nul: bool,
}

impl Default for Parser {
    fn default() -> Self {
        Self {
            state: VTermParserState::Normal,
            in_esc: false,
            intermedlen: 0,
            intermed: [0; INTERMED_MAX],
            csi: CsiState::default(),
            osc: OscState::default(),
            dcs: DcsState::default(),
            callbacks: ptr::null(),
            cbdata: ptr::null_mut(),
            string_initial: false,
            emit_nul: false,
        }
    }
}

// ============================================================================
// VTerm Mode Flags
// ============================================================================

/// VTerm mode flags
#[derive(Debug, Clone, Copy, Default)]
pub struct VTermMode {
    /// UTF-8 mode enabled
    pub(crate) utf8: bool,
    /// 8-bit control codes enabled
    pub(crate) ctrl8bit: bool,
}

// ============================================================================
// VTerm
// ============================================================================

// Re-export VTermState from state module
pub use crate::state::VTermState;

// Re-export VTermScreen from screen module
pub use crate::screen::VTermScreen;

/// Main VTerm structure
#[allow(dead_code)]
pub struct VTerm {
    /// Custom allocator functions
    allocator: VTermAllocatorFunctions,
    /// Custom allocator data
    allocdata: *mut c_void,

    /// Number of rows
    pub(crate) rows: c_int,
    /// Number of columns
    pub(crate) cols: c_int,

    /// Mode flags
    pub(crate) mode: VTermMode,

    /// Parser state
    pub(crate) parser: Parser,

    /// Output callback function
    outfunc: Option<VTermOutputCallback>,
    /// Output callback user data
    outdata: *mut c_void,

    /// Output buffer
    outbuffer: Vec<u8>,
    /// Current position in output buffer
    outbuffer_cur: usize,

    /// Temporary buffer for formatting
    tmpbuffer: Vec<u8>,

    /// State layer (lazily initialized)
    pub(crate) state: Option<Box<VTermState>>,
    /// Screen layer (lazily initialized)
    pub(crate) screen: Option<Box<VTermScreen>>,
}

impl VTerm {
    /// Create a new VTerm with the given dimensions
    pub fn new(rows: c_int, cols: c_int) -> Box<Self> {
        Self::build(&VTermBuilder {
            rows,
            cols,
            ..Default::default()
        })
    }

    /// Create a new VTerm from a builder
    pub fn build(builder: &VTermBuilder) -> Box<Self> {
        let allocator = if builder.allocator.is_null() {
            VTermAllocatorFunctions::default()
        } else {
            unsafe { (*builder.allocator).clone() }
        };

        let outbuffer_len = if builder.outbuffer_len > 0 {
            builder.outbuffer_len
        } else {
            DEFAULT_OUTBUFFER_LEN
        };

        let tmpbuffer_len = if builder.tmpbuffer_len > 0 {
            builder.tmpbuffer_len
        } else {
            DEFAULT_TMPBUFFER_LEN
        };

        Box::new(Self {
            allocator,
            allocdata: builder.allocdata,
            rows: builder.rows,
            cols: builder.cols,
            mode: VTermMode::default(),
            parser: Parser::default(),
            outfunc: None,
            outdata: ptr::null_mut(),
            outbuffer: vec![0u8; outbuffer_len],
            outbuffer_cur: 0,
            tmpbuffer: vec![0u8; tmpbuffer_len],
            state: None,
            screen: None,
        })
    }

    /// Get the terminal size
    #[inline]
    pub fn get_size(&self) -> (c_int, c_int) {
        (self.rows, self.cols)
    }

    /// Set the terminal size
    pub fn set_size(&mut self, rows: c_int, cols: c_int) {
        if rows < 1 || cols < 1 {
            return;
        }

        self.rows = rows;
        self.cols = cols;

        if let Some(callbacks) = unsafe { self.parser.callbacks.as_ref() }
            && let Some(resize) = callbacks.resize
        {
            unsafe {
                resize(rows, cols, self.parser.cbdata);
            }
        }
    }

    /// Get UTF-8 mode
    #[inline]
    pub fn get_utf8(&self) -> bool {
        self.mode.utf8
    }

    /// Set UTF-8 mode
    #[inline]
    pub fn set_utf8(&mut self, is_utf8: bool) {
        self.mode.utf8 = is_utf8;
    }

    /// Set the output callback
    pub fn output_set_callback(&mut self, func: Option<VTermOutputCallback>, user: *mut c_void) {
        self.outfunc = func;
        self.outdata = user;
    }

    /// Push bytes to the output buffer
    pub fn push_output_bytes(&mut self, bytes: &[u8]) {
        if let Some(outfunc) = self.outfunc {
            unsafe {
                outfunc(bytes.as_ptr() as *const c_char, bytes.len(), self.outdata);
            }
            return;
        }

        let remaining = self.outbuffer.len() - self.outbuffer_cur;
        if bytes.len() > remaining {
            return; // Buffer overflow, silently drop
        }

        self.outbuffer[self.outbuffer_cur..self.outbuffer_cur + bytes.len()].copy_from_slice(bytes);
        self.outbuffer_cur += bytes.len();
    }

    /// Push output (alias for push_output_bytes)
    #[inline]
    pub fn push_output(&mut self, bytes: &[u8]) {
        self.push_output_bytes(bytes);
    }

    /// Get the output buffer size
    #[inline]
    pub fn output_get_buffer_size(&self) -> usize {
        self.outbuffer.len()
    }

    /// Get the current output buffer usage
    #[inline]
    pub fn output_get_buffer_current(&self) -> usize {
        self.outbuffer_cur
    }

    /// Get the remaining output buffer space
    #[inline]
    pub fn output_get_buffer_remaining(&self) -> usize {
        self.outbuffer.len() - self.outbuffer_cur
    }

    /// Read from the output buffer
    pub fn output_read(&mut self, buffer: &mut [u8]) -> usize {
        let len = buffer.len().min(self.outbuffer_cur);

        buffer[..len].copy_from_slice(&self.outbuffer[..len]);

        if len < self.outbuffer_cur {
            self.outbuffer.copy_within(len..self.outbuffer_cur, 0);
        }

        self.outbuffer_cur -= len;
        len
    }

    /// Set parser callbacks
    pub fn parser_set_callbacks(
        &mut self,
        callbacks: *const VTermParserCallbacks,
        user: *mut c_void,
    ) {
        self.parser.callbacks = callbacks;
        self.parser.cbdata = user;
    }

    /// Get parser callback data
    #[inline]
    pub fn parser_get_cbdata(&self) -> *mut c_void {
        self.parser.cbdata
    }

    /// Set whether to emit NUL characters
    #[inline]
    pub fn parser_set_emit_nul(&mut self, emit: bool) {
        self.parser.emit_nul = emit;
    }

    /// Get the parser state (for internal use)
    #[inline]
    #[allow(dead_code)]
    pub(crate) fn parser(&self) -> &Parser {
        &self.parser
    }

    /// Get mutable parser state (for internal use)
    #[inline]
    #[allow(dead_code)]
    pub(crate) fn parser_mut(&mut self) -> &mut Parser {
        &mut self.parser
    }

    /// Get the mode flags
    #[inline]
    pub fn mode(&self) -> &VTermMode {
        &self.mode
    }

    /// Get mutable mode flags
    #[inline]
    pub fn mode_mut(&mut self) -> &mut VTermMode {
        &mut self.mode
    }
}

impl Clone for VTermAllocatorFunctions {
    fn clone(&self) -> Self {
        Self {
            malloc: self.malloc,
            free: self.free,
        }
    }
}

// ============================================================================
// FFI Functions
// ============================================================================

/// Create a new VTerm instance
#[unsafe(no_mangle)]
pub extern "C" fn vterm_new(rows: c_int, cols: c_int) -> *mut VTerm {
    Box::into_raw(VTerm::new(rows, cols))
}

/// Create a new VTerm instance from a builder
#[unsafe(no_mangle)]
pub extern "C" fn vterm_build(builder: *const VTermBuilder) -> *mut VTerm {
    if builder.is_null() {
        return ptr::null_mut();
    }
    Box::into_raw(VTerm::build(unsafe { &*builder }))
}

/// Create a new VTerm instance with a custom allocator
#[unsafe(no_mangle)]
pub extern "C" fn vterm_new_with_allocator(
    rows: c_int,
    cols: c_int,
    funcs: *mut VTermAllocatorFunctions,
    allocdata: *mut c_void,
) -> *mut VTerm {
    let builder = VTermBuilder {
        rows,
        cols,
        allocator: funcs,
        allocdata,
        ..Default::default()
    };
    Box::into_raw(VTerm::build(&builder))
}

/// Free a VTerm instance
#[unsafe(no_mangle)]
pub extern "C" fn vterm_free(vt: *mut VTerm) {
    if !vt.is_null() {
        unsafe {
            drop(Box::from_raw(vt));
        }
    }
}

/// Get the terminal size
#[unsafe(no_mangle)]
pub extern "C" fn vterm_get_size(vt: *const VTerm, rowsp: *mut c_int, colsp: *mut c_int) {
    if vt.is_null() {
        return;
    }
    let vt = unsafe { &*vt };
    let (rows, cols) = vt.get_size();
    if !rowsp.is_null() {
        unsafe {
            *rowsp = rows;
        }
    }
    if !colsp.is_null() {
        unsafe {
            *colsp = cols;
        }
    }
}

/// Set the terminal size
#[unsafe(no_mangle)]
pub extern "C" fn vterm_set_size(vt: *mut VTerm, rows: c_int, cols: c_int) {
    if vt.is_null() {
        return;
    }
    unsafe {
        (*vt).set_size(rows, cols);
    }
}

/// Get UTF-8 mode
#[unsafe(no_mangle)]
pub extern "C" fn vterm_get_utf8(vt: *const VTerm) -> c_int {
    if vt.is_null() {
        return 0;
    }
    unsafe { if (*vt).get_utf8() { 1 } else { 0 } }
}

/// Set UTF-8 mode
#[unsafe(no_mangle)]
pub extern "C" fn vterm_set_utf8(vt: *mut VTerm, is_utf8: c_int) {
    if vt.is_null() {
        return;
    }
    unsafe {
        (*vt).set_utf8(is_utf8 != 0);
    }
}

/// Set the output callback
#[unsafe(no_mangle)]
pub extern "C" fn vterm_output_set_callback(
    vt: *mut VTerm,
    func: Option<VTermOutputCallback>,
    user: *mut c_void,
) {
    if vt.is_null() {
        return;
    }
    unsafe {
        (*vt).output_set_callback(func, user);
    }
}

/// Get the output buffer size
#[unsafe(no_mangle)]
pub extern "C" fn vterm_output_get_buffer_size(vt: *const VTerm) -> usize {
    if vt.is_null() {
        return 0;
    }
    unsafe { (*vt).output_get_buffer_size() }
}

/// Get the current output buffer usage
#[unsafe(no_mangle)]
pub extern "C" fn vterm_output_get_buffer_current(vt: *const VTerm) -> usize {
    if vt.is_null() {
        return 0;
    }
    unsafe { (*vt).output_get_buffer_current() }
}

/// Get the remaining output buffer space
#[unsafe(no_mangle)]
pub extern "C" fn vterm_output_get_buffer_remaining(vt: *const VTerm) -> usize {
    if vt.is_null() {
        return 0;
    }
    unsafe { (*vt).output_get_buffer_remaining() }
}

/// Read from the output buffer
#[unsafe(no_mangle)]
pub extern "C" fn vterm_output_read(vt: *mut VTerm, buffer: *mut c_char, len: usize) -> usize {
    if vt.is_null() || buffer.is_null() {
        return 0;
    }
    unsafe {
        let slice = std::slice::from_raw_parts_mut(buffer as *mut u8, len);
        (*vt).output_read(slice)
    }
}

/// Set parser callbacks
#[unsafe(no_mangle)]
pub extern "C" fn vterm_parser_set_callbacks(
    vt: *mut VTerm,
    callbacks: *const VTermParserCallbacks,
    user: *mut c_void,
) {
    if vt.is_null() {
        return;
    }
    unsafe {
        (*vt).parser_set_callbacks(callbacks, user);
    }
}

/// Get parser callback data
#[unsafe(no_mangle)]
pub extern "C" fn vterm_parser_get_cbdata(vt: *mut VTerm) -> *mut c_void {
    if vt.is_null() {
        return ptr::null_mut();
    }
    unsafe { (*vt).parser_get_cbdata() }
}

/// Set whether to emit NUL characters
#[unsafe(no_mangle)]
pub extern "C" fn vterm_parser_set_emit_nul(vt: *mut VTerm, emit: bool) {
    if vt.is_null() {
        return;
    }
    unsafe {
        (*vt).parser_set_emit_nul(emit);
    }
}

/// Check version compatibility
#[unsafe(no_mangle)]
pub extern "C" fn vterm_check_version(major: c_int, minor: c_int) {
    if major != VTERM_VERSION_MAJOR {
        eprintln!(
            "libvterm major version mismatch; {} (wants) != {} (library)",
            major, VTERM_VERSION_MAJOR
        );
        std::process::exit(1);
    }

    if minor > VTERM_VERSION_MINOR {
        eprintln!(
            "libvterm minor version mismatch; {} (wants) > {} (library)",
            minor, VTERM_VERSION_MINOR
        );
        std::process::exit(1);
    }
}

// ============================================================================
// CSI Argument Helpers
// ============================================================================

/// Check if a CSI argument has the MORE flag set
#[inline]
pub const fn csi_arg_has_more(a: i64) -> bool {
    (a as u32 & CSI_ARG_FLAG_MORE) != 0
}

/// Extract the CSI argument value (without flags)
#[inline]
pub const fn csi_arg(a: i64) -> i64 {
    (a as u32 & CSI_ARG_MASK) as i64
}

/// Check if a CSI argument is missing
#[inline]
pub const fn csi_arg_is_missing(a: i64) -> bool {
    csi_arg(a) == CSI_ARG_MISSING
}

/// Get CSI argument or default value
#[inline]
pub const fn csi_arg_or(a: i64, def: i64) -> i64 {
    if csi_arg_is_missing(a) {
        def
    } else {
        csi_arg(a)
    }
}

/// Get CSI argument count (treats 0 and missing as 1)
#[inline]
pub const fn csi_arg_count(a: i64) -> i64 {
    let v = csi_arg(a);
    if v == CSI_ARG_MISSING || v == 0 { 1 } else { v }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_vterm_new() {
        let vt = VTerm::new(24, 80);
        assert_eq!(vt.get_size(), (24, 80));
        assert!(!vt.get_utf8());
    }

    #[test]
    fn test_vterm_set_size() {
        let mut vt = VTerm::new(24, 80);
        vt.set_size(50, 120);
        assert_eq!(vt.get_size(), (50, 120));

        // Invalid sizes should be ignored
        vt.set_size(0, 80);
        assert_eq!(vt.get_size(), (50, 120));
        vt.set_size(24, -1);
        assert_eq!(vt.get_size(), (50, 120));
    }

    #[test]
    fn test_vterm_utf8() {
        let mut vt = VTerm::new(24, 80);
        assert!(!vt.get_utf8());
        vt.set_utf8(true);
        assert!(vt.get_utf8());
        vt.set_utf8(false);
        assert!(!vt.get_utf8());
    }

    #[test]
    fn test_output_buffer() {
        let mut vt = VTerm::new(24, 80);

        assert_eq!(vt.output_get_buffer_size(), DEFAULT_OUTBUFFER_LEN);
        assert_eq!(vt.output_get_buffer_current(), 0);
        assert_eq!(vt.output_get_buffer_remaining(), DEFAULT_OUTBUFFER_LEN);

        vt.push_output_bytes(b"Hello");
        assert_eq!(vt.output_get_buffer_current(), 5);
        assert_eq!(vt.output_get_buffer_remaining(), DEFAULT_OUTBUFFER_LEN - 5);

        let mut buf = [0u8; 10];
        let read = vt.output_read(&mut buf);
        assert_eq!(read, 5);
        assert_eq!(&buf[..5], b"Hello");
        assert_eq!(vt.output_get_buffer_current(), 0);
    }

    #[test]
    fn test_output_buffer_partial_read() {
        let mut vt = VTerm::new(24, 80);

        vt.push_output_bytes(b"Hello World");
        assert_eq!(vt.output_get_buffer_current(), 11);

        let mut buf = [0u8; 5];
        let read = vt.output_read(&mut buf);
        assert_eq!(read, 5);
        assert_eq!(&buf, b"Hello");
        assert_eq!(vt.output_get_buffer_current(), 6);

        let read = vt.output_read(&mut buf);
        assert_eq!(read, 5);
        assert_eq!(&buf, b" Worl");
        assert_eq!(vt.output_get_buffer_current(), 1);
    }

    #[test]
    fn test_builder() {
        let builder = VTermBuilder {
            rows: 50,
            cols: 132,
            outbuffer_len: 8192,
            tmpbuffer_len: 2048,
            ..Default::default()
        };

        let vt = VTerm::build(&builder);
        assert_eq!(vt.get_size(), (50, 132));
        assert_eq!(vt.output_get_buffer_size(), 8192);
        assert_eq!(vt.tmpbuffer.len(), 2048);
    }

    #[test]
    fn test_parser_state() {
        assert!(!VTermParserState::Normal.is_string_state());
        assert!(!VTermParserState::CsiLeader.is_string_state());
        assert!(!VTermParserState::CsiArgs.is_string_state());
        assert!(!VTermParserState::CsiIntermed.is_string_state());
        assert!(!VTermParserState::DcsCommand.is_string_state());
        assert!(VTermParserState::OscCommand.is_string_state());
        assert!(VTermParserState::Osc.is_string_state());
        assert!(VTermParserState::Dcs.is_string_state());
        assert!(VTermParserState::Apc.is_string_state());
        assert!(VTermParserState::Pm.is_string_state());
        assert!(VTermParserState::Sos.is_string_state());
    }

    #[test]
    fn test_csi_arg_helpers() {
        assert!(csi_arg_is_missing(CSI_ARG_MISSING));
        assert!(!csi_arg_is_missing(42));

        assert_eq!(csi_arg_or(CSI_ARG_MISSING, 10), 10);
        assert_eq!(csi_arg_or(42, 10), 42);

        assert_eq!(csi_arg_count(CSI_ARG_MISSING), 1);
        assert_eq!(csi_arg_count(0), 1);
        assert_eq!(csi_arg_count(5), 5);

        let with_more = 42 | CSI_ARG_FLAG_MORE as i64;
        assert!(csi_arg_has_more(with_more));
        assert!(!csi_arg_has_more(42));
        assert_eq!(csi_arg(with_more), 42);
    }

    #[test]
    fn test_ffi_vterm_new_free() {
        let vt = vterm_new(24, 80);
        assert!(!vt.is_null());

        let mut rows: c_int = 0;
        let mut cols: c_int = 0;
        vterm_get_size(vt, &mut rows, &mut cols);
        assert_eq!(rows, 24);
        assert_eq!(cols, 80);

        vterm_free(vt);
    }

    #[test]
    fn test_ffi_vterm_size() {
        let vt = vterm_new(24, 80);

        vterm_set_size(vt, 50, 132);

        let mut rows: c_int = 0;
        let mut cols: c_int = 0;
        vterm_get_size(vt, &mut rows, &mut cols);
        assert_eq!(rows, 50);
        assert_eq!(cols, 132);

        vterm_free(vt);
    }

    #[test]
    fn test_ffi_vterm_utf8() {
        let vt = vterm_new(24, 80);

        assert_eq!(vterm_get_utf8(vt), 0);
        vterm_set_utf8(vt, 1);
        assert_eq!(vterm_get_utf8(vt), 1);
        vterm_set_utf8(vt, 0);
        assert_eq!(vterm_get_utf8(vt), 0);

        vterm_free(vt);
    }

    #[test]
    fn test_ffi_output_buffer() {
        let vt = vterm_new(24, 80);

        assert_eq!(vterm_output_get_buffer_size(vt), DEFAULT_OUTBUFFER_LEN);
        assert_eq!(vterm_output_get_buffer_current(vt), 0);

        // Push some data via Rust API
        unsafe {
            (*vt).push_output_bytes(b"Test");
        }

        assert_eq!(vterm_output_get_buffer_current(vt), 4);

        let mut buf = [0i8; 10];
        let read = vterm_output_read(vt, buf.as_mut_ptr(), buf.len());
        assert_eq!(read, 4);

        vterm_free(vt);
    }

    #[test]
    fn test_ffi_null_safety() {
        // All FFI functions should handle null pointers gracefully
        vterm_free(ptr::null_mut());
        vterm_get_size(ptr::null(), ptr::null_mut(), ptr::null_mut());
        vterm_set_size(ptr::null_mut(), 24, 80);
        assert_eq!(vterm_get_utf8(ptr::null()), 0);
        vterm_set_utf8(ptr::null_mut(), 1);
        assert_eq!(vterm_output_get_buffer_size(ptr::null()), 0);
        assert_eq!(vterm_output_get_buffer_current(ptr::null()), 0);
        assert_eq!(vterm_output_get_buffer_remaining(ptr::null()), 0);
        assert_eq!(vterm_output_read(ptr::null_mut(), ptr::null_mut(), 0), 0);
    }
}
