use crate::EnhanceError;
use rubato::{
    Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct AudioEnhanceConfig {
    pub target_sample_rate: Option<u32>,
    pub soft_limit: bool,
    pub tpdf_dither_s16: bool,
}

/// Transparent soft limiter: identity for `|x| <= 0.95`, smooth tanh knee approaching `±1.0`.
pub fn soft_limit_samples(samples: &mut [f32]) {
    for s in samples {
        let a = s.abs();
        if a > 0.95 {
            let knee = 0.95 + 0.05 * ((a - 0.95) / 0.05).tanh();
            *s = knee.copysign(*s);
        }
    }
}

/// High-quality polyphase sinc resampler for interleaved `f32` PCM.
pub fn resample_interleaved_f32(
    samples: &[f32],
    channels: usize,
    src_rate: u32,
    dst_rate: u32,
) -> Result<Vec<f32>, EnhanceError> {
    if channels == 0 || src_rate == 0 || dst_rate == 0 {
        return Err(EnhanceError::Resample("Invalid sample rate or channel count".into()));
    }
    if src_rate == dst_rate || samples.is_empty() {
        return Ok(samples.to_vec());
    }

    let in_frames = samples.len() / channels;
    let expected_out = ((in_frames as u64 * dst_rate as u64) + (src_rate as u64 / 2)) / src_rate as u64;
    let chunk_size = 1024usize;
    let params = SincInterpolationParameters {
        sinc_len: 256,
        f_cutoff: 0.95,
        interpolation: SincInterpolationType::Linear,
        oversampling_factor: 256,
        window: WindowFunction::BlackmanHarris2,
    };
    let ratio = dst_rate as f64 / src_rate as f64;
    let mut resampler = SincFixedIn::<f32>::new(ratio, 2.0, params, chunk_size, channels)
        .map_err(|e| EnhanceError::Resample(e.to_string()))?;

    let mut planar_in: Vec<Vec<f32>> = vec![Vec::with_capacity(in_frames); channels];
    for frame in samples.chunks_exact(channels) {
        for (ch, &v) in frame.iter().enumerate() {
            planar_in[ch].push(v);
        }
    }

    let mut planar_out: Vec<Vec<f32>> = vec![Vec::with_capacity(expected_out as usize + 1024); channels];
    let delay = resampler.output_delay();

    let mut pos = 0usize;
    let mut chunk_buf: Vec<Vec<f32>> = vec![vec![0.0f32; chunk_size]; channels];
    while pos < in_frames {
        let take = (in_frames - pos).min(chunk_size);
        for ch in 0..channels {
            chunk_buf[ch][..take].copy_from_slice(&planar_in[ch][pos..pos + take]);
            if take < chunk_size {
                chunk_buf[ch][take..].fill(0.0);
            }
        }
        let out = resampler
            .process(&chunk_buf, None)
            .map_err(|e| EnhanceError::Resample(e.to_string()))?;
        for ch in 0..channels {
            planar_out[ch].extend_from_slice(&out[ch]);
        }
        pos += take;
    }

    // Flush filter delay tail.
    let flush_chunks = (delay as f64 / chunk_size as f64).ceil() as usize + 1;
    for ch in 0..channels {
        chunk_buf[ch].fill(0.0);
    }
    for _ in 0..flush_chunks {
        let out = resampler
            .process(&chunk_buf, None)
            .map_err(|e| EnhanceError::Resample(e.to_string()))?;
        for ch in 0..channels {
            planar_out[ch].extend_from_slice(&out[ch]);
        }
    }

    let start = delay.min(planar_out[0].len());
    let available = planar_out[0].len().saturating_sub(start);
    let keep = (expected_out as usize).min(available);

    let mut interleaved = Vec::with_capacity(keep * channels);
    for i in 0..keep {
        for ch in 0..channels {
            interleaved.push(planar_out[ch][start + i]);
        }
    }
    Ok(interleaved)
}

/// Deterministic TPDF-dithered `f32 -> i16` quantization.
pub fn f32_to_i16_tpdf_dithered(samples: &[f32]) -> Vec<i16> {
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next_u = || -> f32 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 40) as f32 / (1u32 << 24) as f32
    };
    samples
        .iter()
        .map(|&s| {
            let dither = next_u() - next_u(); // TPDF in (-1, +1) LSB
            (s * 32768.0 + dither).round().clamp(-32768.0, 32767.0) as i16
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    #[test]
    fn soft_limiter_preserves_headroom_and_limits_overs() {
        let mut s = [0.5f32, -0.5, 1.3, -1.5];
        soft_limit_samples(&mut s);
        assert_eq!(s[0], 0.5);
        assert_eq!(s[1], -0.5);
        assert!(s[2] > 0.95 && s[2] <= 1.0);
        assert!(s[3] < -0.95 && s[3] >= -1.0);
    }

    #[test]
    fn resamples_37800_to_48000_cleanly() {
        let src_rate = 37800u32;
        let dst_rate = 48000u32;
        let frames = 3780usize; // 0.1 s
        let mut input = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let v = 0.5 * (TAU * 440.0 * i as f32 / src_rate as f32).sin();
            input.push(v);
            input.push(-v);
        }
        let out = resample_interleaved_f32(&input, 2, src_rate, dst_rate).unwrap();
        let out_frames = out.len() / 2;
        assert_eq!(out_frames, 4800);
        let peak = out.iter().map(|v| v.abs()).fold(0.0f32, f32::max);
        assert!(peak > 0.45 && peak < 0.55, "unexpected peak: {peak}");
    }
}
