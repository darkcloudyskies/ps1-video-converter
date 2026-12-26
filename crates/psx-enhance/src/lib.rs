pub mod audio;
pub mod chroma;
pub mod color_pipeline;
pub mod deblock;
pub mod metrics;

pub use audio::{AudioEnhanceConfig, f32_to_i16_tpdf_dithered, resample_interleaved_f32, soft_limit_samples};
pub use chroma::{ChromaUpsampleMode, YCbCr444Frame, upsample_chroma};
pub use color_pipeline::{
    AspectMode, ColorSpaceOut, DitherMode, pack_rgb24, pack_rgb48_be, pack_yuv420p8,
    pack_yuv420p10le, pack_yuv444p10le,
};
pub use deblock::{DeblockStrength, dct_8x8, deblock_frame, max_quantization_deviation};
pub use metrics::{blockiness_index, make_side_by_side_rgb24, psnr_rgb24};

use psx_mdec::{DecodedMdecFrame, IdctMode, YCbCrFrame, idct_frame};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum EnhanceError {
    #[error("Audio resampling error: {0}")]
    Resample(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EnhancePreset {
    Off,
    Fidelity,
    #[default]
    Restored,
    Strong,
}

#[derive(Debug, Clone, Copy)]
pub struct EnhanceConfig {
    pub idct_mode: IdctMode,
    pub deblock: DeblockStrength,
    pub chroma: ChromaUpsampleMode,
    pub dither: DitherMode,
    pub aspect: AspectMode,
}

impl EnhanceConfig {
    pub fn from_preset(preset: EnhancePreset) -> Self {
        match preset {
            EnhancePreset::Off => Self {
                idct_mode: IdctMode::HardwareAccurate,
                deblock: DeblockStrength::Off,
                chroma: ChromaUpsampleMode::Nearest,
                dither: DitherMode::None,
                aspect: AspectMode::Square,
            },
            EnhancePreset::Fidelity => Self {
                idct_mode: IdctMode::Analytical,
                deblock: DeblockStrength::Off,
                chroma: ChromaUpsampleMode::Bicubic,
                dither: DitherMode::Bayer8x8,
                aspect: AspectMode::Square,
            },
            EnhancePreset::Restored => Self {
                idct_mode: IdctMode::Analytical,
                deblock: DeblockStrength::Standard,
                chroma: ChromaUpsampleMode::LumaGuided,
                dither: DitherMode::Bayer8x8,
                aspect: AspectMode::Square,
            },
            EnhancePreset::Strong => Self {
                idct_mode: IdctMode::Analytical,
                deblock: DeblockStrength::Strong,
                chroma: ChromaUpsampleMode::LumaGuided,
                dither: DitherMode::Bayer8x8,
                aspect: AspectMode::Square,
            },
        }
    }
}

impl Default for EnhanceConfig {
    fn default() -> Self {
        Self::from_preset(EnhancePreset::Restored)
    }
}

#[derive(Debug, Clone)]
pub struct EnhancedFrame {
    pub yuv420: YCbCrFrame,
    pub yuv444: YCbCr444Frame,
}

pub fn enhance_frame(mdec: &DecodedMdecFrame, cfg: &EnhanceConfig) -> EnhancedFrame {
    let mut yuv420 = idct_frame(mdec, cfg.idct_mode);
    if cfg.deblock != DeblockStrength::Off {
        deblock_frame(mdec, &mut yuv420, cfg.deblock);
    }
    let yuv444 = upsample_chroma(&yuv420, cfg.chroma);
    EnhancedFrame { yuv420, yuv444 }
}
