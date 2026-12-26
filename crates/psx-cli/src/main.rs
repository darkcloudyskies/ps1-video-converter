use clap::{Parser, Subcommand, ValueEnum};
use psx_adpcm::XaAdpcmDecoder;
use psx_disc::DiscImage;
use psx_enhance::{
    AspectMode, ChromaUpsampleMode, DeblockStrength, DitherMode, EnhanceConfig, EnhancePreset,
    blockiness_index, enhance_frame, make_side_by_side_rgb24, max_quantization_deviation,
    pack_rgb24, psnr_rgb24, resample_interleaved_f32, soft_limit_samples,
};
use psx_export::{
    ExportOptions, ExportPreset, WavFormat, export_video, write_rgb24_png, write_wav,
    write_wav_dithered,
};
use psx_index::{DiscSpeed, demux_frame_bytes, index_disc};
use psx_mdec::{IdctMode, decode_str_frame};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(name = "psx-cli", about = "Clean-room PlayStation 1 audio/video extractor & converter")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Clone, Copy, ValueEnum)]
enum PresetArg {
    Shareable,
    MkvH264,
    Lossless,
    Av1,
    Prores,
    PngSeq,
    Png16Seq,
}

impl From<PresetArg> for ExportPreset {
    fn from(p: PresetArg) -> Self {
        match p {
            PresetArg::Shareable => ExportPreset::Shareable,
            PresetArg::MkvH264 => ExportPreset::MkvH264,
            PresetArg::Lossless => ExportPreset::Lossless,
            PresetArg::Av1 => ExportPreset::Av1,
            PresetArg::Prores => ExportPreset::ProRes,
            PresetArg::PngSeq => ExportPreset::PngSeq,
            PresetArg::Png16Seq => ExportPreset::Png16Seq,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum EnhanceArg {
    Off,
    Fidelity,
    Restored,
    Strong,
}

impl From<EnhanceArg> for EnhancePreset {
    fn from(e: EnhanceArg) -> Self {
        match e {
            EnhanceArg::Off => EnhancePreset::Off,
            EnhanceArg::Fidelity => EnhancePreset::Fidelity,
            EnhanceArg::Restored => EnhancePreset::Restored,
            EnhanceArg::Strong => EnhancePreset::Strong,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum DeblockArg {
    Off,
    Subtle,
    Standard,
    Strong,
}

impl From<DeblockArg> for DeblockStrength {
    fn from(d: DeblockArg) -> Self {
        match d {
            DeblockArg::Off => DeblockStrength::Off,
            DeblockArg::Subtle => DeblockStrength::Subtle,
            DeblockArg::Standard => DeblockStrength::Standard,
            DeblockArg::Strong => DeblockStrength::Strong,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum ChromaArg {
    Nearest,
    Bilinear,
    Bicubic,
    LumaGuided,
}

impl From<ChromaArg> for ChromaUpsampleMode {
    fn from(c: ChromaArg) -> Self {
        match c {
            ChromaArg::Nearest => ChromaUpsampleMode::Nearest,
            ChromaArg::Bilinear => ChromaUpsampleMode::Bilinear,
            ChromaArg::Bicubic => ChromaUpsampleMode::Bicubic,
            ChromaArg::LumaGuided => ChromaUpsampleMode::LumaGuided,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum DitherArg {
    None,
    Bayer,
    ErrorDiffusion,
}

impl From<DitherArg> for DitherMode {
    fn from(d: DitherArg) -> Self {
        match d {
            DitherArg::None => DitherMode::None,
            DitherArg::Bayer => DitherMode::Bayer8x8,
            DitherArg::ErrorDiffusion => DitherMode::ErrorDiffusion,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum AspectArg {
    Square,
    NtscCrt,
    PalCrt,
    #[value(name = "4:3")]
    Force4x3,
}

impl From<AspectArg> for AspectMode {
    fn from(a: AspectArg) -> Self {
        match a {
            AspectArg::Square => AspectMode::Square,
            AspectArg::NtscCrt => AspectMode::NtscCrt,
            AspectArg::PalCrt => AspectMode::PalCrt,
            AspectArg::Force4x3 => AspectMode::Force4x3,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum IdctArg {
    Analytical,
    Hardware,
}

impl From<IdctArg> for IdctMode {
    fn from(m: IdctArg) -> Self {
        match m {
            IdctArg::Analytical => IdctMode::Analytical,
            IdctArg::Hardware => IdctMode::HardwareAccurate,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum SpeedArg {
    #[value(name = "2x")]
    Double2x,
    #[value(name = "1x")]
    Single1x,
}

impl From<SpeedArg> for DiscSpeed {
    fn from(s: SpeedArg) -> Self {
        match s {
            SpeedArg::Double2x => DiscSpeed::Double2x,
            SpeedArg::Single1x => DiscSpeed::Single1x,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum WavFormatArg {
    S16,
    F32,
}

#[derive(clap::Args)]
struct EnhanceFlags {
    #[arg(long, value_enum, default_value_t = EnhanceArg::Restored)]
    enhance: EnhanceArg,
    #[arg(long, value_enum)]
    idct: Option<IdctArg>,
    #[arg(long, value_enum)]
    deblock: Option<DeblockArg>,
    #[arg(long, value_enum)]
    chroma: Option<ChromaArg>,
    #[arg(long, value_enum)]
    dither: Option<DitherArg>,
    #[arg(long, value_enum, default_value_t = AspectArg::Square)]
    aspect: AspectArg,
}

impl EnhanceFlags {
    fn to_config(&self) -> EnhanceConfig {
        let mut cfg = EnhanceConfig::from_preset(self.enhance.into());
        if let Some(m) = self.idct {
            cfg.idct_mode = m.into();
        }
        if let Some(d) = self.deblock {
            cfg.deblock = d.into();
        }
        if let Some(c) = self.chroma {
            cfg.chroma = c.into();
        }
        if let Some(di) = self.dither {
            cfg.dither = di.into();
        }
        cfg.aspect = self.aspect.into();
        cfg
    }
}

#[derive(Subcommand)]
enum Commands {
    /// Scan a BIN/CUE disc image and list discovered video/audio streams.
    Index {
        disc: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Convert a single video stream (with optional paired XA audio).
    Convert {
        disc: PathBuf,
        #[arg(long)]
        video: usize,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, value_enum, default_value_t = PresetArg::Shareable)]
        preset: PresetArg,
        #[arg(long, value_enum, default_value_t = SpeedArg::Double2x)]
        speed: SpeedArg,
        /// Audio stream ID, or "none" to omit audio. Defaults to first paired audio stream.
        #[arg(long)]
        audio: Option<String>,
        /// Limit number of video frames exported (useful for quick checks).
        #[arg(long)]
        max_frames: Option<usize>,
        #[command(flatten)]
        enhance: EnhanceFlags,
    },
    /// Extract a standalone XA audio stream to WAV.
    ExtractAudio {
        disc: PathBuf,
        #[arg(long)]
        audio: usize,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, value_enum, default_value_t = WavFormatArg::S16)]
        format: WavFormatArg,
        /// Optional polyphase sinc resample target rate (e.g. 48000).
        #[arg(long)]
        resample: Option<u32>,
        /// Apply deterministic TPDF dither when writing s16 WAV.
        #[arg(long)]
        dither: bool,
    },
    /// Convert all indexed video streams on a disc into an output directory.
    ConvertAll {
        disc: PathBuf,
        #[arg(short, long)]
        output_dir: PathBuf,
        #[arg(long, value_enum, default_value_t = PresetArg::Shareable)]
        preset: PresetArg,
        #[arg(long, value_enum, default_value_t = SpeedArg::Double2x)]
        speed: SpeedArg,
        #[command(flatten)]
        enhance: EnhanceFlags,
    },
    /// Export raw vs restored comparison PNGs and quality metrics for a single frame.
    Compare {
        disc: PathBuf,
        #[arg(long)]
        video: usize,
        /// 0-indexed frame number within the stream.
        #[arg(long)]
        frame: usize,
        #[arg(short, long)]
        output_dir: PathBuf,
        #[arg(long, value_enum, default_value_t = EnhanceArg::Restored)]
        enhance: EnhanceArg,
    },
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Index { disc: path, json } => {
            let disc = DiscImage::open(&path)?;
            let idx = index_disc(&disc);
            if json {
                println!("{}", serde_json::to_string_pretty(&idx)?);
                return Ok(());
            }
            println!("Disc: {} ({} sectors)", idx.source_path, idx.sector_count);
            for w in &idx.warnings {
                println!("Warning: {w}");
            }
            println!("ISO 9660 files: {}", idx.iso_files.len());
            println!("\nVideo streams ({}):", idx.video_streams.len());
            for v in &idx.video_streams {
                let iso = v.iso_path.as_deref().unwrap_or("-");
                println!(
                    "  [{:3}] {} {}x{} v{} | {} frames | {:.2}s | sec {}-{} | f{}c{} | audio={:?}",
                    v.id, iso, v.width, v.height, v.version, v.frame_count, v.duration_sec_2x,
                    v.start_sector, v.end_sector, v.xa_file, v.xa_channel, v.associated_audio_ids
                );
            }
            println!("\nAudio streams ({}):", idx.audio_streams.len());
            for a in &idx.audio_streams {
                let iso = a.iso_path.as_deref().unwrap_or("-");
                let ch = if a.coding.stereo { "stereo" } else { "mono" };
                println!(
                    "  [{:3}] {} {}Hz {} {}-bit | {} sec | {:.2}s | sec {}-{} | f{}c{} | video={:?}",
                    a.id, iso, a.coding.sample_rate, ch, a.coding.bits_per_sample,
                    a.sector_count, a.duration_sec_2x, a.start_sector, a.end_sector,
                    a.xa_file, a.xa_channel, a.associated_video_id
                );
            }
        }
        Commands::Convert {
            disc: path,
            video: vid_id,
            output,
            preset,
            speed,
            audio,
            max_frames,
            enhance,
        } => {
            let disc = DiscImage::open(&path)?;
            for w in disc.warnings() {
                eprintln!("warning: {w}");
            }
            let idx = index_disc(&disc);
            let vs = idx
                .video_streams
                .get(vid_id)
                .ok_or_else(|| format!("Video stream {vid_id} not found"))?;
            let aus = match audio.as_deref() {
                Some("none") => None,
                Some(s) => {
                    let id: usize = s.parse()?;
                    Some(
                        idx.audio_streams
                            .get(id)
                            .ok_or_else(|| format!("Audio stream {id} not found"))?,
                    )
                }
                None => vs
                    .associated_audio_ids
                    .first()
                    .and_then(|&id| idx.audio_streams.get(id)),
            };
            let opts = ExportOptions {
                preset: preset.into(),
                enhance: enhance.to_config(),
                speed: speed.into(),
                max_frames,
            };
            let report = export_video(&disc, vs, aus, &output, &opts)?;
            println!(
                "Exported {} frames, {} audio sectors (rate={:?} Hz) -> {}",
                report.frames_written,
                report.audio_sectors_written,
                report.audio_sample_rate,
                output.display()
            );
            for w in report.warnings.iter().take(10) {
                eprintln!("warning: {w}");
            }
            if report.warnings.len() > 10 {
                eprintln!("warning: ... and {} more", report.warnings.len() - 10);
            }
        }
        Commands::ExtractAudio {
            disc: path,
            audio: aud_id,
            output,
            format,
            resample,
            dither,
        } => {
            let disc = DiscImage::open(&path)?;
            let idx = index_disc(&disc);
            let aus = idx
                .audio_streams
                .get(aud_id)
                .ok_or_else(|| format!("Audio stream {aud_id} not found"))?;
            let mut dec = XaAdpcmDecoder::new(aus.coding);
            let mut pcm = Vec::new();
            for &lba in &aus.sectors {
                if let Some(sec) = disc.read_sector(lba) {
                    dec.decode_sector(sec.user_data(), &mut pcm);
                }
            }
            soft_limit_samples(&mut pcm);
            let ch = aus.coding.channels();
            let mut out_rate = aus.coding.sample_rate;
            if let Some(target) = resample
                && target != out_rate
            {
                pcm = resample_interleaved_f32(&pcm, ch as usize, out_rate, target)?;
                out_rate = target;
            }
            let fmt = match format {
                WavFormatArg::S16 => WavFormat::Pcm16,
                WavFormatArg::F32 => WavFormat::Float32,
            };
            if dither {
                write_wav_dithered(&output, &pcm, out_rate, ch, fmt)?;
            } else {
                write_wav(&output, &pcm, out_rate, ch, fmt)?;
            }
            println!(
                "Extracted {} sample frames ({} Hz) -> {}",
                pcm.len() / ch as usize,
                out_rate,
                output.display()
            );
        }
        Commands::ConvertAll {
            disc: path,
            output_dir,
            preset,
            speed,
            enhance,
        } => {
            let disc = DiscImage::open(&path)?;
            let idx = index_disc(&disc);
            std::fs::create_dir_all(&output_dir)?;
            let exp_preset: ExportPreset = preset.into();
            let opts = ExportOptions {
                preset: exp_preset,
                enhance: enhance.to_config(),
                speed: speed.into(),
                max_frames: None,
            };
            for vs in &idx.video_streams {
                let aus = vs
                    .associated_audio_ids
                    .first()
                    .and_then(|&id| idx.audio_streams.get(id));
                let name = if matches!(exp_preset, ExportPreset::PngSeq | ExportPreset::Png16Seq) {
                    format!("video_{:03}", vs.id)
                } else {
                    format!("video_{:03}.{}", vs.id, exp_preset.default_extension())
                };
                let out = output_dir.join(name);
                let report = export_video(&disc, vs, aus, &out, &opts)?;
                println!(
                    "Video {:03}: {} frames, {} audio sectors -> {}",
                    vs.id, report.frames_written, report.audio_sectors_written, out.display()
                );
            }
        }
        Commands::Compare {
            disc: path,
            video: vid_id,
            frame: frame_idx,
            output_dir,
            enhance,
        } => {
            let disc = DiscImage::open(&path)?;
            let idx = index_disc(&disc);
            let vs = idx
                .video_streams
                .get(vid_id)
                .ok_or_else(|| format!("Video stream {vid_id} not found"))?;
            let frame_ref = vs
                .frames
                .get(frame_idx)
                .ok_or_else(|| format!("Frame {frame_idx} out of range ({} frames)", vs.frames.len()))?;
            let bs = demux_frame_bytes(&disc, frame_ref);
            let mdec = decode_str_frame(&bs, frame_ref.width as u32, frame_ref.height as u32)?;

            let raw_cfg = EnhanceConfig::from_preset(EnhancePreset::Off);
            let enh_cfg = EnhanceConfig::from_preset(enhance.into());

            let raw = enhance_frame(&mdec, &raw_cfg);
            let enh = enhance_frame(&mdec, &enh_cfg);

            let raw_rgb = pack_rgb24(&raw.yuv444, raw_cfg.dither);
            let enh_rgb = pack_rgb24(&enh.yuv444, enh_cfg.dither);

            std::fs::create_dir_all(&output_dir)?;
            let w = frame_ref.width as u32;
            let h = frame_ref.height as u32;
            write_rgb24_png(output_dir.join("raw.png"), w, h, &raw_rgb)?;
            write_rgb24_png(output_dir.join("enhanced.png"), w, h, &enh_rgb)?;
            let (cw, ch, sbs) =
                make_side_by_side_rgb24(&raw_rgb, &enh_rgb, frame_ref.width as usize, frame_ref.height as usize);
            write_rgb24_png(output_dir.join("comparison.png"), cw, ch, &sbs)?;

            let b_raw = blockiness_index(&raw.yuv444.y, frame_ref.width as usize, frame_ref.height as usize);
            let b_enh = blockiness_index(&enh.yuv444.y, frame_ref.width as usize, frame_ref.height as usize);
            let b_drop = if b_raw > 0.0 {
                (b_raw - b_enh) / b_raw * 100.0
            } else {
                0.0
            };
            let psnr = psnr_rgb24(&raw_rgb, &enh_rgb);
            let pocs_dev = max_quantization_deviation(&mdec, &enh.yuv420);

            println!(
                "Frame {} ({}x{}, STR v{}, qscale={})",
                frame_idx, frame_ref.width, frame_ref.height, mdec.version, mdec.qscale
            );
            println!("  Blockiness (raw -> enhanced): {b_raw:.4} -> {b_enh:.4} ({b_drop:+.2}%)");
            println!("  PSNR (raw vs enhanced):       {psnr:.2} dB");
            println!("  Max POCS quant deviation:     {pocs_dev:.6}");
            println!("  Wrote raw.png, enhanced.png, comparison.png -> {}", output_dir.display());
        }
    }
    Ok(())
}
