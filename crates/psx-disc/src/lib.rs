pub mod cue;
pub mod disc;
pub mod iso9660;
pub mod sector;

pub use cue::{CueFile, CueFileEntry, CueTrack, CueTrackMode, parse_cue, resolve_cue_bin_path};
pub use disc::DiscImage;
pub use iso9660::{IsoFile, parse_iso9660};
pub use sector::{SectorSize, SectorView, XaSubheader};

use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DiscError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Invalid CUE sheet: {0}")]
    InvalidCue(String),
    #[error("Missing BIN file referenced by CUE '{expected}' in {dir}")]
    MissingBinFile { expected: String, dir: PathBuf },
    #[error("Unsupported track mode: {0}")]
    UnsupportedTrackMode(String),
    #[error("Unsupported disc image format: {0}")]
    UnsupportedFormat(String),
}
