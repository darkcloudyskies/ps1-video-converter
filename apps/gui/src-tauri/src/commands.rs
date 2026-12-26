use crate::sector_map::{SectorMapBin, build_sector_map};
use crate::state::{AppState, CachedFrame, LoadedDiscState};
use psx_adpcm::XaAdpcmDecoder;
use psx_disc::{DiscImage, IsoFile};
use psx_enhance::{
    AspectMode, ChromaUpsampleMode, DeblockStrength, DitherMode, EnhanceConfig, EnhancePreset,
    blockiness_index, enhance_frame, f32_to_i16_tpdf_dithered, max_quantization_deviation,
    pack_rgb24, psnr_rgb24, resample_interleaved_f32, soft_limit_samples,
};
use psx_export::{
    ExportOptions, ExportPreset, WavFormat, export_video_with_progress, find_ffmpeg_version,
    write_wav, write_wav_dithered,
};
use psx_index::{DiscIndex, DiscSpeed, VideoStream, XaAudioStream, demux_frame_bytes, index_disc};
use psx_mdec::{DecodedMdecFrame, IdctMode, decode_str_frame};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, State};

#[derive(Debug, Clone, Serialize)]
pub struct EnvStatus {
    pub ffmpeg_version: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiscSummary {
    pub source_path: String,
    pub sector_count: u32,
    pub warnings: Vec<String>,
    pub iso_file_count: usize,
    pub video_streams: Vec<VideoStream>,
    pub audio_streams: Vec<XaAudioStream>,
    pub sector_map: Vec<SectorMapBin>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EnhanceDto {
    pub preset: String,
    pub idct_mode: String,
    pub deblock: String,
    pub chroma: String,
    pub dither: String,
    pub aspect: String,
}

impl EnhanceDto {
    pub fn to_config(&self) -> EnhanceConfig {
        let base = match self.preset.as_str() {
            "off" => EnhancePreset::Off,
            "fidelity" => EnhancePreset::Fidelity,
            "strong" => EnhancePreset::Strong,
            _ => EnhancePreset::Restored,
        };
        let mut cfg = EnhanceConfig::from_preset(base);
        cfg.idct_mode = match self.idct_mode.as_str() {
            "hardware" => IdctMode::HardwareAccurate,
            _ => IdctMode::Analytical,
        };
        cfg.deblock = match self.deblock.as_str() {
            "off" => DeblockStrength::Off,
            "subtle" => DeblockStrength::Subtle,
            "strong" => DeblockStrength::Strong,
            _ => DeblockStrength::Standard,
        };
        cfg.chroma = match self.chroma.as_str() {
            "nearest" => ChromaUpsampleMode::Nearest,
            "bilinear" => ChromaUpsampleMode::Bilinear,
            "bicubic" => ChromaUpsampleMode::Bicubic,
            _ => ChromaUpsampleMode::LumaGuided,
        };
        cfg.dither = match self.dither.as_str() {
            "none" => DitherMode::None,
            "error_diffusion" => DitherMode::ErrorDiffusion,
            _ => DitherMode::Bayer8x8,
        };
        cfg.aspect = match self.aspect.as_str() {
            "ntsc_crt" => AspectMode::NtscCrt,
            "pal_crt" => AspectMode::PalCrt,
            "force_4x3" => AspectMode::Force4x3,
            _ => AspectMode::Square,
        };
        cfg
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FrameMetricsDto {
    pub width: u32,
    pub height: u32,
    pub version: u16,
    pub qscale: u16,
    pub blockiness_raw: f64,
    pub blockiness_enh: f64,
    pub psnr: f64,
    pub pocs_dev: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ExportJobRequest {
    pub video_id: usize,
    pub audio_id: Option<usize>,
    pub output_path: String,
    pub preset: String,
    pub speed: String,
    pub enhance: EnhanceDto,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AudioExtractRequest {
    pub audio_id: usize,
    pub output_path: String,
    pub resample_hz: Option<u32>,
    pub dither: bool,
    pub float32: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportProgressEvent {
    pub job_id: u64,
    pub label: String,
    pub status: String,
    pub frames_done: usize,
    pub total_frames: usize,
    pub output_path: String,
    pub error: Option<String>,
}

fn parse_preset(s: &str) -> ExportPreset {
    match s {
        "mkv_h264" => ExportPreset::MkvH264,
        "lossless" => ExportPreset::Lossless,
        "av1" => ExportPreset::Av1,
        "prores" => ExportPreset::ProRes,
        "png_seq" => ExportPreset::PngSeq,
        "png16_seq" => ExportPreset::Png16Seq,
        _ => ExportPreset::Shareable,
    }
}

fn parse_speed(s: &str) -> DiscSpeed {
    if s == "1x" {
        DiscSpeed::Single1x
    } else {
        DiscSpeed::Double2x
    }
}

pub fn rgb24_to_rgba(rgb: &[u8]) -> Vec<u8> {
    let px_count = rgb.len() / 3;
    let mut out = Vec::with_capacity(px_count * 4);
    for c in rgb.chunks_exact(3) {
        out.push(c[0]);
        out.push(c[1]);
        out.push(c[2]);
        out.push(255);
    }
    out
}

fn get_or_decode_frame(
    loaded: &Arc<Mutex<LoadedDiscState>>,
    video_id: usize,
    frame_idx: usize,
) -> Result<Arc<DecodedMdecFrame>, String> {
    let (disc, index, cached) = {
        let mut guard = loaded.lock().map_err(|e| e.to_string())?;
        let disc = guard.disc.clone().ok_or("No disc is currently loaded")?;
        let index = guard.index.clone().ok_or("No disc is currently loaded")?;
        let cached = guard.get_cached_frame(video_id, frame_idx);
        (disc, index, cached)
    };

    if let Some(mdec) = cached {
        return Ok(mdec);
    }

    let vs = index
        .video_streams
        .get(video_id)
        .ok_or_else(|| format!("Video stream {video_id} not found"))?;
    let frame_ref = vs
        .frames
        .get(frame_idx)
        .ok_or_else(|| format!("Frame {frame_idx} out of range"))?;
    let bs = demux_frame_bytes(&disc, frame_ref);
    let mdec = Arc::new(
        decode_str_frame(&bs, frame_ref.width as u32, frame_ref.height as u32)
            .map_err(|e| e.to_string())?,
    );

    if let Ok(mut guard) = loaded.lock() {
        guard.put_cached_frame(CachedFrame {
            video_id,
            frame_idx,
            mdec: mdec.clone(),
        });
    }
    Ok(mdec)
}

fn encode_wav_in_memory(samples: &[f32], sample_rate: u32, channels: u16) -> Vec<u8> {
    let pcm16 = f32_to_i16_tpdf_dithered(samples);
    let data_bytes = (pcm16.len() * 2) as u32;
    let mut buf = Vec::with_capacity(44 + data_bytes as usize);
    let block_align = channels * 2;
    let byte_rate = sample_rate * block_align as u32;
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36u32 + data_bytes).to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&channels.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&block_align.to_le_bytes());
    buf.extend_from_slice(&16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    for s in pcm16 {
        buf.extend_from_slice(&s.to_le_bytes());
    }
    buf
}

#[tauri::command]
pub fn check_environment() -> EnvStatus {
    EnvStatus {
        ffmpeg_version: find_ffmpeg_version(),
    }
}

#[tauri::command]
pub async fn open_disc(path: String, state: State<'_, AppState>) -> Result<DiscSummary, String> {
    let loaded = state.loaded.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let disc = Arc::new(DiscImage::open(&path).map_err(|e| e.to_string())?);
        let index = Arc::new(index_disc(&disc));
        let sector_map = build_sector_map(&index, 4096);
        let summary = DiscSummary {
            source_path: index.source_path.clone(),
            sector_count: index.sector_count,
            warnings: index.warnings.clone(),
            iso_file_count: index.iso_files.len(),
            video_streams: index.video_streams.clone(),
            audio_streams: index.audio_streams.clone(),
            sector_map,
        };

        let mut guard = loaded.lock().map_err(|e| e.to_string())?;
        guard.disc = Some(disc);
        guard.index = Some(index);
        guard.cached_frames.clear();
        Ok(summary)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn render_frame_rgba(
    video_id: usize,
    frame_idx: usize,
    mode: String,
    enhance: EnhanceDto,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let loaded = state.loaded.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mdec = get_or_decode_frame(&loaded, video_id, frame_idx)?;
        if mode == "both" {
            let raw_cfg = EnhanceConfig::from_preset(EnhancePreset::Off);
            let enh_cfg = enhance.to_config();
            let raw = enhance_frame(&mdec, &raw_cfg);
            let enh = enhance_frame(&mdec, &enh_cfg);
            let raw_rgba = rgb24_to_rgba(&pack_rgb24(&raw.yuv444, raw_cfg.dither));
            let enh_rgba = rgb24_to_rgba(&pack_rgb24(&enh.yuv444, enh_cfg.dither));
            let mut out = Vec::with_capacity(raw_rgba.len() + enh_rgba.len());
            out.extend_from_slice(&raw_rgba);
            out.extend_from_slice(&enh_rgba);
            Ok(Response::new(out))
        } else {
            let cfg = if mode == "raw" {
                EnhanceConfig::from_preset(EnhancePreset::Off)
            } else {
                enhance.to_config()
            };
            let enhanced = enhance_frame(&mdec, &cfg);
            let rgb = pack_rgb24(&enhanced.yuv444, cfg.dither);
            Ok(Response::new(rgb24_to_rgba(&rgb)))
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_frame_metrics(
    video_id: usize,
    frame_idx: usize,
    enhance: EnhanceDto,
    state: State<'_, AppState>,
) -> Result<FrameMetricsDto, String> {
    let loaded = state.loaded.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mdec = get_or_decode_frame(&loaded, video_id, frame_idx)?;
        let raw_cfg = EnhanceConfig::from_preset(EnhancePreset::Off);
        let enh_cfg = enhance.to_config();
        let raw = enhance_frame(&mdec, &raw_cfg);
        let enh = enhance_frame(&mdec, &enh_cfg);
        let raw_rgb = pack_rgb24(&raw.yuv444, raw_cfg.dither);
        let enh_rgb = pack_rgb24(&enh.yuv444, enh_cfg.dither);
        Ok(FrameMetricsDto {
            width: mdec.width,
            height: mdec.height,
            version: mdec.version,
            qscale: mdec.qscale,
            blockiness_raw: blockiness_index(
                &raw.yuv444.y,
                mdec.width as usize,
                mdec.height as usize,
            ),
            blockiness_enh: blockiness_index(
                &enh.yuv444.y,
                mdec.width as usize,
                mdec.height as usize,
            ),
            psnr: psnr_rgb24(&raw_rgb, &enh_rgb),
            pocs_dev: max_quantization_deviation(&mdec, &enh.yuv420),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn render_audio_preview_wav(
    audio_id: usize,
    max_seconds: Option<f32>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let loaded = state.loaded.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (disc, index) = {
            let guard = loaded.lock().map_err(|e| e.to_string())?;
            (
                guard.disc.clone().ok_or("No disc is currently loaded")?,
                guard.index.clone().ok_or("No disc is currently loaded")?,
            )
        };
        let aus = index
            .audio_streams
            .get(audio_id)
            .ok_or_else(|| format!("Audio stream {audio_id} not found"))?;
        let max_sec = max_seconds.unwrap_or(30.0).max(1.0);
        let max_frames = (aus.coding.sample_rate as f32 * max_sec) as usize;
        let ch = aus.coding.channels() as usize;

        let mut dec = XaAdpcmDecoder::new(aus.coding);
        let mut pcm = Vec::new();
        for &lba in &aus.sectors {
            if pcm.len() / ch >= max_frames {
                break;
            }
            if let Some(sec) = disc.read_sector(lba) {
                dec.decode_sector(sec.user_data(), &mut pcm);
            }
        }
        soft_limit_samples(&mut pcm);
        let keep = (max_frames * ch).min(pcm.len());
        Ok(Response::new(encode_wav_in_memory(
            &pcm[..keep],
            aus.coding.sample_rate,
            aus.coding.channels(),
        )))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn start_export(
    req: ExportJobRequest,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<u64, String> {
    let (disc, index) = {
        let guard = state.loaded.lock().map_err(|e| e.to_string())?;
        (
            guard.disc.clone().ok_or("No disc is currently loaded")?,
            guard.index.clone().ok_or("No disc is currently loaded")?,
        )
    };
    let vs = index
        .video_streams
        .get(req.video_id)
        .ok_or_else(|| format!("Video stream {} not found", req.video_id))?
        .clone();
    let aus = req
        .audio_id
        .and_then(|id| index.audio_streams.get(id))
        .cloned();
    let job_id = state.alloc_job_id();
    let label = vs
        .iso_path
        .clone()
        .unwrap_or_else(|| format!("Video #{}", vs.id));
    let output_path = req.output_path.clone();
    let total_frames = vs.frames.len();
    let opts = ExportOptions {
        preset: parse_preset(&req.preset),
        enhance: req.enhance.to_config(),
        speed: parse_speed(&req.speed),
        max_frames: None,
    };

    std::thread::spawn(move || {
        let app_ev = app.clone();
        let lbl = label.clone();
        let out_p = output_path.clone();
        let res = export_video_with_progress(
            &disc,
            &vs,
            aus.as_ref(),
            PathBuf::from(&output_path),
            &opts,
            |done, total| {
                if done == 0 || done == total || done.is_multiple_of(5) {
                    let _ = app_ev.emit(
                        "export-progress",
                        ExportProgressEvent {
                            job_id,
                            label: lbl.clone(),
                            status: "running".into(),
                            frames_done: done,
                            total_frames: total,
                            output_path: out_p.clone(),
                            error: None,
                        },
                    );
                }
            },
        );
        match res {
            Ok(report) => {
                let _ = app.emit(
                    "export-progress",
                    ExportProgressEvent {
                        job_id,
                        label,
                        status: "done".into(),
                        frames_done: report.frames_written,
                        total_frames,
                        output_path,
                        error: None,
                    },
                );
            }
            Err(e) => {
                let _ = app.emit(
                    "export-progress",
                    ExportProgressEvent {
                        job_id,
                        label,
                        status: "error".into(),
                        frames_done: 0,
                        total_frames,
                        output_path,
                        error: Some(e.to_string()),
                    },
                );
            }
        }
    });

    Ok(job_id)
}

#[tauri::command]
pub fn start_audio_extract(
    req: AudioExtractRequest,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<u64, String> {
    let (disc, index) = {
        let guard = state.loaded.lock().map_err(|e| e.to_string())?;
        (
            guard.disc.clone().ok_or("No disc is currently loaded")?,
            guard.index.clone().ok_or("No disc is currently loaded")?,
        )
    };
    let aus = index
        .audio_streams
        .get(req.audio_id)
        .ok_or_else(|| format!("Audio stream {} not found", req.audio_id))?
        .clone();
    let job_id = state.alloc_job_id();
    let label = format!(
        "Audio #{} ({})",
        aus.id,
        aus.iso_path.as_deref().unwrap_or("XA")
    );
    let output_path = req.output_path.clone();
    let total = aus.sectors.len();

    std::thread::spawn(move || {
        let _ = app.emit(
            "export-progress",
            ExportProgressEvent {
                job_id,
                label: label.clone(),
                status: "running".into(),
                frames_done: 0,
                total_frames: total,
                output_path: output_path.clone(),
                error: None,
            },
        );
        let run_res: Result<(), String> = (|| {
            let mut dec = XaAdpcmDecoder::new(aus.coding);
            let mut pcm = Vec::new();
            for &lba in &aus.sectors {
                if let Some(sec) = disc.read_sector(lba) {
                    dec.decode_sector(sec.user_data(), &mut pcm);
                }
            }
            soft_limit_samples(&mut pcm);
            let ch = aus.coding.channels();
            let mut rate = aus.coding.sample_rate;
            if let Some(target) = req.resample_hz
                && target != rate
            {
                pcm = resample_interleaved_f32(&pcm, ch as usize, rate, target)
                    .map_err(|e| e.to_string())?;
                rate = target;
            }
            let fmt = if req.float32 {
                WavFormat::Float32
            } else {
                WavFormat::Pcm16
            };
            if req.dither {
                write_wav_dithered(&output_path, &pcm, rate, ch, fmt).map_err(|e| e.to_string())?;
            } else {
                write_wav(&output_path, &pcm, rate, ch, fmt).map_err(|e| e.to_string())?;
            }
            Ok(())
        })();

        match run_res {
            Ok(()) => {
                let _ = app.emit(
                    "export-progress",
                    ExportProgressEvent {
                        job_id,
                        label,
                        status: "done".into(),
                        frames_done: total,
                        total_frames: total,
                        output_path,
                        error: None,
                    },
                );
            }
            Err(err) => {
                let _ = app.emit(
                    "export-progress",
                    ExportProgressEvent {
                        job_id,
                        label,
                        status: "error".into(),
                        frames_done: 0,
                        total_frames: total,
                        output_path,
                        error: Some(err),
                    },
                );
            }
        }
    });

    Ok(job_id)
}

#[allow(dead_code)]
fn _keep_types_used(_: (&DiscIndex, &IsoFile)) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb24_converts_to_rgba() {
        let out = rgb24_to_rgba(&[10, 20, 30, 40, 50, 60]);
        assert_eq!(out, vec![10, 20, 30, 255, 40, 50, 60, 255]);
    }

    #[test]
    fn enhance_dto_maps_all_fields() {
        let dto = EnhanceDto {
            preset: "strong".into(),
            idct_mode: "hardware".into(),
            deblock: "subtle".into(),
            chroma: "bicubic".into(),
            dither: "error_diffusion".into(),
            aspect: "force_4x3".into(),
        };
        let cfg = dto.to_config();
        assert_eq!(cfg.idct_mode, IdctMode::HardwareAccurate);
        assert_eq!(cfg.deblock, DeblockStrength::Subtle);
        assert_eq!(cfg.chroma, ChromaUpsampleMode::Bicubic);
        assert_eq!(cfg.dither, DitherMode::ErrorDiffusion);
        assert_eq!(cfg.aspect, AspectMode::Force4x3);
    }

    #[test]
    fn frame_cache_evicts_oldest_at_capacity() {
        let mut state = LoadedDiscState::default();
        let make_frame = |q: u16| {
            Arc::new(DecodedMdecFrame {
                width: 16,
                height: 16,
                mb_width: 1,
                mb_height: 1,
                version: 2,
                qscale: q,
                macroblocks: Vec::new(),
                warnings: Vec::new(),
            })
        };

        for i in 0..10 {
            state.put_cached_frame(CachedFrame {
                video_id: 0,
                frame_idx: i,
                mdec: make_frame(i as u16),
            });
            // Touch frame 0 once after inserting 7 so frame 1 becomes LRU when 8 is inserted.
            if i == 7 {
                assert!(state.get_cached_frame(0, 0).is_some());
            }
        }

        assert_eq!(state.cached_frames.len(), crate::state::MAX_CACHED_FRAMES);
        assert!(state.get_cached_frame(0, 1).is_none());
        assert!(state.get_cached_frame(0, 2).is_none());
        assert!(state.get_cached_frame(0, 0).is_some());
        assert!(state.get_cached_frame(0, 9).is_some());
    }
}
