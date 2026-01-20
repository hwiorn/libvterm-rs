//! libvterm-rs: A Rust port of libvterm
//!
//! This library provides terminal emulation functionality compatible with
//! the original C libvterm library.

pub mod color;
pub mod encoding;
pub mod graphics;
pub mod input;
pub mod parser;
pub mod pen;
pub mod screen;
pub mod state;
pub mod types;
pub mod unicode;
pub mod vterm;

pub use color::*;
pub use encoding::*;
pub use graphics::*;
pub use input::*;
pub use parser::*;
pub use pen::*;
pub use screen::*;
pub use state::*;
pub use types::*;
pub use unicode::*;
pub use vterm::*;
