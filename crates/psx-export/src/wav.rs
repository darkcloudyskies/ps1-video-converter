use crate::ExportError;
use psx_adpcm::f32_to_i16_clamped;
use psx_enhance::f32_to_i16_tpdf_dithered;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WavFormat {
    Pcm16,
    Float32,
}

pub fn write_wav(
    path: impl AsRef<Path>,
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
    format: WavFormat,
) -> Result<(), ExportError> {
    write_wav_inner(path, samples, sample_rate, channels, format, false)
}

pub fn write_wav_dithered(
    path: impl AsRef<Path>,
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
    format: WavFormat,
) -> Result<(), ExportError> {
    write_wav_inner(path, samples, sample_rate, channels, format, true)
}

fn write_wav_inner(
    path: impl AsRef<Path>,
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
    format: WavFormat,
    tpdf_dither: bool,
) -> Result<(), ExportError> {
    if let Some(parent) = path.as_ref().parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let file = File::create(path)?;
    let mut w = BufWriter::new(file);

    let (audio_format, bits_per_sample): (u16, u16) = match format {
        WavFormat::Pcm16 => (1, 16),
        WavFormat::Float32 => (3, 32),
    };
    let bytes_per_sample = (bits_per_sample / 8) as u32;
    let block_align = channels * (bits_per_sample / 8);
    let byte_rate = sample_rate * block_align as u32;
    let data_bytes = (samples.len() as u32).saturating_mul(bytes_per_sample);
    let riff_size = 36u32.saturating_add(data_bytes);

    w.write_all(b"RIFF")?;
    w.write_all(&riff_size.to_le_bytes())?;
    w.write_all(b"WAVE")?;

    w.write_all(b"fmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&audio_format.to_le_bytes())?;
    w.write_all(&channels.to_le_bytes())?;
    w.write_all(&sample_rate.to_le_bytes())?;
    w.write_all(&byte_rate.to_le_bytes())?;
    w.write_all(&block_align.to_le_bytes())?;
    w.write_all(&bits_per_sample.to_le_bytes())?;

    w.write_all(b"data")?;
    w.write_all(&data_bytes.to_le_bytes())?;
    match format {
        WavFormat::Pcm16 => {
            let quantized = if tpdf_dither {
                f32_to_i16_tpdf_dithered(samples)
            } else {
                f32_to_i16_clamped(samples)
            };
            for s in quantized {
                w.write_all(&s.to_le_bytes())?;
            }
        }
        WavFormat::Float32 => {
            for &s in samples {
                w.write_all(&s.to_le_bytes())?;
            }
        }
    }
    w.flush()?;
    Ok(())
}
