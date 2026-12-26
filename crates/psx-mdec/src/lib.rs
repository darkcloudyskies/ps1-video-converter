pub mod bitstream;
pub mod color;
pub mod decoder;
pub mod idct;
pub mod vlc;

pub use color::YCbCrFrame;
pub use decoder::{DecodedMdecFrame, MdecBlock, MdecMacroblock, decode_str_frame};
pub use idct::{IdctMode, PSX_DEFAULT_QUANT_MATRIX, idct_frame};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum MdecError {
    #[error("Frame data too short (need at least 8 bytes, got {0})")]
    FrameTooShort(usize),
    #[error("Invalid STR frame magic 0x{0:04X} (expected 0x3800)")]
    InvalidMagic(u16),
    #[error("Unsupported STR bitstream version: {0}")]
    UnsupportedVersion(u16),
    #[error("Invalid VLC code at bit offset {0}")]
    InvalidVlc(usize),
    #[error("Run-length overflow in block ({0} >= 64)")]
    RunLengthOverflow(usize),
    #[error("Unexpected end of bitstream at bit offset {0}")]
    UnexpectedEof(usize),
}
