use crate::ExportError;
use crate::ebml::{
    EbmlAudioFormat, EbmlColorInfo, EbmlMuxer, EbmlVideoFormat, EbmlVideoPixelFormat,
};
use crate::png_seq::{write_rgb24_png, write_rgb48_png};
use psx_adpcm::XaAdpcmDecoder;
use psx_disc::DiscImage;
use psx_enhance::{
    ChromaUpsampleMode, ColorSpaceOut, EnhanceConfig, enhance_frame, pack_rgb24, pack_rgb48_be,
    pack_yuv420p10le, pack_yuv444p10le, resample_interleaved_f32, soft_limit_samples,
};
use psx_index::{
    DiscSpeed, VideoStream, XaAudioStream, audio_sector_pts_us, demux_frame_bytes, frame_pts_us,
};
use psx_mdec::decode_str_frame;
use std::io::{BufWriter, Read};
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportPreset {
    Shareable,
    MkvH264,
    Lossless,
    Av1,
    ProRes,
    PngSeq,
    Png16Seq,
}

impl ExportPreset {
    pub fn default_extension(self) -> &'static str {
        match self {
            ExportPreset::Shareable => "mp4",
            ExportPreset::MkvH264 | ExportPreset::Lossless | ExportPreset::Av1 => "mkv",
            ExportPreset::ProRes => "mov",
            ExportPreset::PngSeq | ExportPreset::Png16Seq => "png",
        }
    }

    pub fn color_space(self) -> ColorSpaceOut {
        match self {
            ExportPreset::Lossless => ColorSpaceOut::Bt601Full,
            _ => ColorSpaceOut::Bt709Limited,
        }
    }

    pub fn target_audio_rate(self) -> Option<u32> {
        match self {
            ExportPreset::Shareable | ExportPreset::Av1 | ExportPreset::ProRes => Some(48_000),
            ExportPreset::MkvH264 | ExportPreset::Lossless => None,
            ExportPreset::PngSeq | ExportPreset::Png16Seq => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExportOptions {
    pub preset: ExportPreset,
    pub enhance: EnhanceConfig,
    pub speed: DiscSpeed,
    pub max_frames: Option<usize>,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            preset: ExportPreset::Shareable,
            enhance: EnhanceConfig::default(),
            speed: DiscSpeed::Double2x,
            max_frames: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExportReport {
    pub frames_written: usize,
    pub audio_sectors_written: usize,
    pub audio_sample_rate: Option<u32>,
    pub warnings: Vec<String>,
}

fn decode_aligned_audio(
    disc: &DiscImage,
    audio: &XaAudioStream,
    origin_sector: u32,
    last_frame_end: u32,
    speed: DiscSpeed,
) -> (Vec<f32>, usize, u64) {
    let cut = audio
        .sectors
        .iter()
        .position(|&s| s > last_frame_end + 16)
        .unwrap_or(audio.sectors.len());
    let sectors = &audio.sectors[..cut];
    if sectors.is_empty() {
        return (Vec::new(), 0, 0);
    }

    let coding = audio.coding;
    let ch = coding.channels() as usize;
    let rate = coding.sample_rate as u64;
    let expected_frames = coding.samples_per_sector() as u64;
    let sector_dur_us = expected_frames * 1_000_000 / rate;

    let first_pts_us = audio_sector_pts_us(sectors[0], origin_sector, speed);
    let mut dec = XaAdpcmDecoder::new(coding);
    let mut pcm: Vec<f32> = Vec::with_capacity(sectors.len() * coding.samples_per_sector() * ch);
    let mut emitted_frames = 0u64;
    let mut sectors_decoded = 0usize;

    for &lba in sectors {
        let Some(sec) = disc.read_sector(lba) else {
            continue;
        };
        let pts_us = audio_sector_pts_us(lba, origin_sector, speed);
        let cur_pts_us = first_pts_us + emitted_frames * 1_000_000 / rate;
        if pts_us > cur_pts_us + (sector_dur_us * 3 / 2) {
            let gap_frames = ((pts_us - cur_pts_us) * rate) / 1_000_000;
            pcm.resize(pcm.len() + gap_frames as usize * ch, 0.0);
            emitted_frames += gap_frames;
        }
        let before = pcm.len();
        dec.decode_sector(sec.user_data(), &mut pcm);
        emitted_frames += ((pcm.len() - before) / ch) as u64;
        sectors_decoded += 1;
    }

    soft_limit_samples(&mut pcm);
    (pcm, sectors_decoded, first_pts_us)
}

pub fn find_ffmpeg_version() -> Option<String> {
    let out = Command::new("ffmpeg").arg("-version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines().next().map(|l| l.trim().to_string())
}

pub fn export_video(
    disc: &DiscImage,
    video: &VideoStream,
    audio: Option<&XaAudioStream>,
    output: impl AsRef<Path>,
    opts: &ExportOptions,
) -> Result<ExportReport, ExportError> {
    export_video_with_progress(disc, video, audio, output, opts, |_, _| {})
}

pub fn export_video_with_progress<F: FnMut(usize, usize)>(
    disc: &DiscImage,
    video: &VideoStream,
    audio: Option<&XaAudioStream>,
    output: impl AsRef<Path>,
    opts: &ExportOptions,
    mut on_progress: F,
) -> Result<ExportReport, ExportError> {
    let output = output.as_ref();
    let frame_count = opts
        .max_frames
        .map_or(video.frames.len(), |m| m.min(video.frames.len()));
    if frame_count == 0 {
        return Err(ExportError::InvalidParams("Video stream has no frames".into()));
    }
    on_progress(0, frame_count);

    if matches!(opts.preset, ExportPreset::PngSeq | ExportPreset::Png16Seq) {
        std::fs::create_dir_all(output)?;
        let mut warnings = Vec::new();
        let mut written = 0usize;
        for (i, frame_ref) in video.frames.iter().take(frame_count).enumerate() {
            let bs = demux_frame_bytes(disc, frame_ref);
            let mdec = match decode_str_frame(&bs, frame_ref.width as u32, frame_ref.height as u32) {
                Ok(m) => m,
                Err(e) => {
                    warnings.push(format!("Frame {} failed: {e}", frame_ref.frame_number));
                    continue;
                }
            };
            warnings.extend(mdec.warnings.iter().cloned());
            let enhanced = enhance_frame(&mdec, &opts.enhance);
            let path = output.join(format!("frame_{:06}.png", i + 1));
            if opts.preset == ExportPreset::Png16Seq {
                let rgb48 = pack_rgb48_be(&enhanced.yuv444);
                write_rgb48_png(&path, frame_ref.width as u32, frame_ref.height as u32, &rgb48)?;
            } else {
                let rgb24 = pack_rgb24(&enhanced.yuv444, opts.enhance.dither);
                write_rgb24_png(&path, frame_ref.width as u32, frame_ref.height as u32, &rgb24)?;
            }
            written += 1;
            on_progress(written, frame_count);
        }
        return Ok(ExportReport {
            frames_written: written,
            audio_sectors_written: 0,
            audio_sample_rate: None,
            warnings,
        });
    }

    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }

    let width = (video.width as u32) & !1;
    let height = (video.height as u32) & !1;
    let cs = opts.preset.color_space();
    let use_444 = opts.enhance.chroma != ChromaUpsampleMode::Nearest;
    let pipe_pix = if use_444 {
        EbmlVideoPixelFormat::Yuv444p10le
    } else {
        EbmlVideoPixelFormat::Yuv420p10le
    };

    let origin_sector = match audio {
        Some(a) => video.frames[0].end_sector.min(a.start_sector),
        None => video.frames[0].end_sector,
    };
    let last_frame_end = video.frames[frame_count - 1].end_sector;

    // Decode & optionally resample XA audio cleanly to target rate (48 kHz for AAC/Opus/ProRes).
    let (audio_pcm, audio_sectors_written, audio_first_pts_us, audio_rate, audio_channels) =
        match audio {
            Some(a) => {
                let (pcm_native, count, first_pts) =
                    decode_aligned_audio(disc, a, origin_sector, last_frame_end, opts.speed);
                let src_rate = a.coding.sample_rate;
                let ch = a.coding.channels();
                let dst_rate = opts.preset.target_audio_rate().unwrap_or(src_rate);
                let pcm = if dst_rate != src_rate && !pcm_native.is_empty() {
                    resample_interleaved_f32(&pcm_native, ch as usize, src_rate, dst_rate)?
                } else {
                    pcm_native
                };
                (pcm, count, first_pts, Some(dst_rate), ch)
            }
            None => (Vec::new(), 0, 0, None, 0),
        };

    let ebml_audio = audio_rate.map(|sample_rate| EbmlAudioFormat {
        sample_rate,
        channels: audio_channels,
    });

    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"]);
    cmd.args(["-f", "matroska", "-i", "pipe:0"]);
    cmd.args(["-map", "0:v:0"]);
    if ebml_audio.is_some() {
        cmd.args(["-map", "0:a:0"]);
    }
    cmd.args(["-fps_mode", "passthrough"]);

    let sar_filter = opts
        .enhance
        .aspect
        .sar(width, height)
        .map(|(n, d)| format!("setsar={n}/{d}"));

    let add_vf = |cmd: &mut Command, base: Option<&str>| {
        let mut parts = Vec::new();
        if let Some(b) = base {
            parts.push(b.to_string());
        }
        if let Some(s) = &sar_filter {
            parts.push(s.clone());
        }
        if !parts.is_empty() {
            cmd.args(["-vf", &parts.join(",")]);
        }
    };

    match opts.preset {
        ExportPreset::Shareable => {
            add_vf(&mut cmd, Some("format=yuv420p"));
            cmd.args([
                "-c:v", "libx264", "-crf", "18", "-preset", "medium",
                "-color_range", "tv",
                "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
            ]);
            if ebml_audio.is_some() {
                cmd.args(["-c:a", "aac", "-b:a", "192k"]);
            }
            cmd.args(["-movflags", "+faststart"]);
        }
        ExportPreset::MkvH264 => {
            add_vf(&mut cmd, use_444.then_some("format=yuv444p10le"));
            cmd.args([
                "-c:v", "libx264", "-crf", "17", "-preset", "medium",
                "-color_range", "tv",
                "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
            ]);
            if ebml_audio.is_some() {
                cmd.args(["-c:a", "flac"]);
            }
        }
        ExportPreset::Lossless => {
            add_vf(&mut cmd, None);
            cmd.args([
                "-c:v", "ffv1", "-level", "3", "-g", "1",
                "-color_range", "pc",
                "-colorspace", "bt470bg", "-color_primaries", "smpte170m", "-color_trc", "smpte170m",
            ]);
            if ebml_audio.is_some() {
                cmd.args(["-c:a", "flac"]);
            }
        }
        ExportPreset::Av1 => {
            add_vf(&mut cmd, Some("format=yuv420p10le"));
            cmd.args([
                "-c:v", "libsvtav1", "-crf", "22", "-preset", "6",
                "-color_range", "tv",
                "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
            ]);
            if ebml_audio.is_some() {
                cmd.args(["-c:a", "libopus", "-b:a", "192k"]);
            }
        }
        ExportPreset::ProRes => {
            add_vf(&mut cmd, Some("format=yuv422p10le"));
            cmd.args([
                "-c:v", "prores_ks", "-profile:v", "3",
                "-color_range", "tv",
                "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
            ]);
            if ebml_audio.is_some() {
                cmd.args(["-c:a", "pcm_s24le"]);
            }
        }
        ExportPreset::PngSeq | ExportPreset::Png16Seq => unreachable!(),
    }

    cmd.arg(output);
    cmd.stdin(Stdio::piped()).stderr(Stdio::piped());

    let mut child = cmd.spawn()?;
    let stdin = child.stdin.take().expect("piped stdin");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let stderr_handle = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });

    let mut muxer = EbmlMuxer::new(
        BufWriter::with_capacity(512 * 1024, stdin),
        EbmlVideoFormat {
            width,
            height,
            pixel_format: pipe_pix,
            color: EbmlColorInfo::from_colorspace(cs),
        },
        ebml_audio,
    )?;

    let mut warnings = Vec::new();
    let mut v_idx = 0usize;
    let mut a_frame_cursor = 0usize;
    let a_ch = audio_channels as usize;
    let total_a_frames = if a_ch > 0 { audio_pcm.len() / a_ch } else { 0 };
    let a_chunk_frames = 2048usize;
    let mut pcm_bytes = Vec::with_capacity(a_chunk_frames * a_ch.max(1) * 4);
    let mut frames_written = 0usize;

    let write_res: Result<(), ExportError> = (|| {
        while v_idx < frame_count || a_frame_cursor < total_a_frames {
            let next_v_pts = (v_idx < frame_count)
                .then(|| frame_pts_us(&video.frames[v_idx], origin_sector, opts.speed));
            let next_a_pts = (a_frame_cursor < total_a_frames).then(|| {
                let rate = audio_rate.unwrap() as u64;
                audio_first_pts_us + (a_frame_cursor as u64 * 1_000_000) / rate
            });

            let do_audio = match (next_v_pts, next_a_pts) {
                (Some(vp), Some(ap)) => ap <= vp,
                (None, Some(_)) => true,
                _ => false,
            };

            if do_audio {
                let take = (total_a_frames - a_frame_cursor).min(a_chunk_frames);
                let slice = &audio_pcm[a_frame_cursor * a_ch..(a_frame_cursor + take) * a_ch];
                pcm_bytes.clear();
                for &s in slice {
                    pcm_bytes.extend_from_slice(&s.to_le_bytes());
                }
                muxer.write_audio_packet(next_a_pts.unwrap(), &pcm_bytes)?;
                a_frame_cursor += take;
            } else {
                let frame_ref = &video.frames[v_idx];
                let pts = next_v_pts.unwrap();
                v_idx += 1;
                let bs = demux_frame_bytes(disc, frame_ref);
                let mdec =
                    match decode_str_frame(&bs, frame_ref.width as u32, frame_ref.height as u32) {
                        Ok(m) => m,
                        Err(e) => {
                            warnings.push(format!("Frame {} failed: {e}", frame_ref.frame_number));
                            continue;
                        }
                    };
                if !mdec.warnings.is_empty() && warnings.len() < 32 {
                    warnings.extend(mdec.warnings.iter().cloned());
                }
                let enhanced = enhance_frame(&mdec, &opts.enhance);
                let packed = if use_444 {
                    pack_yuv444p10le(&enhanced.yuv444, cs, opts.enhance.dither)
                } else {
                    pack_yuv420p10le(&enhanced.yuv420, cs, opts.enhance.dither)
                };
                muxer.write_video_frame(pts, &packed)?;
                frames_written += 1;
                on_progress(frames_written, frame_count);
            }
        }
        Ok(())
    })();

    let _ = muxer.finish();
    let status = child.wait()?;
    let stderr_text = stderr_handle.join().unwrap_or_default();

    if let Err(e) = write_res {
        if !status.success() {
            return Err(ExportError::FfmpegFailed {
                status: status.to_string(),
                stderr: format!("{e}; ffmpeg stderr: {stderr_text}"),
            });
        }
        return Err(e);
    }
    if !status.success() {
        return Err(ExportError::FfmpegFailed {
            status: status.to_string(),
            stderr: stderr_text,
        });
    }

    Ok(ExportReport {
        frames_written,
        audio_sectors_written,
        audio_sample_rate: audio_rate,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    #[test]
    fn ebml_pipes_yuv444p10le_and_f32_audio_to_ffv1_mkv() {
        let dir = std::env::temp_dir().join("psx_export_ebml_10bit_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out_mkv = dir.join("test10.mkv");

        let width = 64u32;
        let height = 48u32;
        let sample_rate = 37800u32;
        let channels = 2u16;

        let mut cmd = Command::new("ffmpeg");
        cmd.args([
            "-hide_banner", "-loglevel", "error", "-y",
            "-f", "matroska", "-i", "pipe:0",
            "-fps_mode", "passthrough",
            "-c:v", "ffv1", "-level", "3", "-g", "1",
            "-c:a", "flac",
        ])
        .arg(&out_mkv)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped());

        let mut child = cmd.spawn().expect("ffmpeg must be in PATH");
        let stdin = child.stdin.take().unwrap();
        let mut muxer = EbmlMuxer::new(
            BufWriter::new(stdin),
            EbmlVideoFormat {
                width,
                height,
                pixel_format: EbmlVideoPixelFormat::Yuv444p10le,
                color: EbmlColorInfo::from_colorspace(ColorSpaceOut::Bt601Full),
            },
            Some(EbmlAudioFormat {
                sample_rate,
                channels,
            }),
        )
        .unwrap();

        let n = (width * height) as usize;
        for f in 0..10u64 {
            let mut frame = Vec::with_capacity(n * 6);
            let y_val = (100 + f * 70) as u16;
            for _ in 0..n {
                frame.extend_from_slice(&y_val.to_le_bytes());
            }
            for _ in 0..(n * 2) {
                frame.extend_from_slice(&512u16.to_le_bytes());
            }
            muxer.write_video_frame(f * 66_667, &frame).unwrap();
        }
        let mut pcm = Vec::with_capacity(sample_rate as usize * channels as usize * 4 / 2);
        for i in 0..(sample_rate / 2) {
            let s = 0.25 * (TAU * 440.0 * i as f32 / sample_rate as f32).sin();
            pcm.extend_from_slice(&s.to_le_bytes());
            pcm.extend_from_slice(&s.to_le_bytes());
        }
        muxer.write_audio_packet(0, &pcm).unwrap();
        muxer.finish().unwrap();

        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "ffmpeg failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );

        let probe = Command::new("ffprobe")
            .args([
                "-v", "error",
                "-show_entries", "stream=codec_type,codec_name,pix_fmt,width,height,sample_rate",
                "-of", "default=noprint_wrappers=1",
            ])
            .arg(&out_mkv)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&probe.stdout);
        assert!(text.contains("codec_name=ffv1"), "{text}");
        assert!(text.contains("pix_fmt=yuv444p10le"), "{text}");
        assert!(text.contains("codec_name=flac"), "{text}");
        assert!(text.contains("sample_rate=37800"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
