pub mod ebml;
pub mod ffmpeg;
pub mod png_seq;
pub mod wav;

pub use ebml::{EbmlAudioFormat, EbmlColorInfo, EbmlMuxer, EbmlVideoFormat, EbmlVideoPixelFormat};
pub use ffmpeg::{
    ExportOptions, ExportPreset, ExportReport, export_video, export_video_with_progress,
    find_ffmpeg_version,
};
pub use png_seq::{write_rgb24_png, write_rgb48_png};
pub use wav::{WavFormat, write_wav, write_wav_dithered};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("PNG encoding error: {0}")]
    Png(#[from] png::EncodingError),
    #[error("Enhancement error: {0}")]
    Enhance(#[from] psx_enhance::EnhanceError),
    #[error("FFmpeg failed ({status}): {stderr}")]
    FfmpegFailed { status: String, stderr: String },
    #[error("Invalid export parameters: {0}")]
    InvalidParams(String),
}
