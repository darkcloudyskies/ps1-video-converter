export interface EnvStatus {
  ffmpeg_version: string | null;
}

export interface XaCodingDto {
  stereo: boolean;
  sample_rate: number;
  bits_per_sample: number;
  emphasis: boolean;
}

export interface VideoStreamDto {
  id: number;
  iso_path: string | null;
  xa_file: number;
  xa_channel: number;
  width: number;
  height: number;
  version: number;
  start_sector: number;
  end_sector: number;
  frame_count: number;
  duration_sec_2x: number;
  associated_audio_ids: number[];
}

export interface XaAudioStreamDto {
  id: number;
  iso_path: string | null;
  xa_file: number;
  xa_channel: number;
  coding: XaCodingDto;
  start_sector: number;
  end_sector: number;
  sector_count: number;
  duration_sec_2x: number;
  associated_video_id: number | null;
}

export interface SectorMapBin {
  start_lba: number;
  end_lba: number;
  kind: number; // 0=empty, 1=iso, 2=audio, 3=video
  stream_id: number | null;
}

export interface DiscSummary {
  source_path: string;
  sector_count: number;
  warnings: string[];
  iso_file_count: number;
  video_streams: VideoStreamDto[];
  audio_streams: XaAudioStreamDto[];
  sector_map: SectorMapBin[];
}

export type EnhancePresetId = "off" | "fidelity" | "restored" | "strong";
export type IdctModeId = "analytical" | "hardware";
export type DeblockId = "off" | "subtle" | "standard" | "strong";
export type ChromaId = "nearest" | "bilinear" | "bicubic" | "luma_guided";
export type DitherId = "none" | "bayer" | "error_diffusion";
export type AspectId = "square" | "ntsc_crt" | "pal_crt" | "force_4x3";
export type ExportPresetId =
  | "shareable"
  | "mkv_h264"
  | "lossless"
  | "av1"
  | "prores"
  | "png_seq"
  | "png16_seq";

export interface EnhanceSettings {
  preset: EnhancePresetId;
  idct_mode: IdctModeId;
  deblock: DeblockId;
  chroma: ChromaId;
  dither: DitherId;
  aspect: AspectId;
}

export interface FrameMetricsDto {
  width: number;
  height: number;
  version: number;
  qscale: number;
  blockiness_raw: number;
  blockiness_enh: number;
  psnr: number;
  pocs_dev: number;
}

export interface ExportProgressEvent {
  job_id: number;
  label: string;
  status: "running" | "done" | "error";
  frames_done: number;
  total_frames: number;
  output_path: string;
  error: string | null;
}

export const ENHANCE_PRESETS: Record<EnhancePresetId, Omit<EnhanceSettings, "aspect">> = {
  off: { preset: "off", idct_mode: "hardware", deblock: "off", chroma: "nearest", dither: "none" },
  fidelity: { preset: "fidelity", idct_mode: "analytical", deblock: "off", chroma: "bicubic", dither: "bayer" },
  restored: { preset: "restored", idct_mode: "analytical", deblock: "standard", chroma: "luma_guided", dither: "bayer" },
  strong: { preset: "strong", idct_mode: "analytical", deblock: "strong", chroma: "luma_guided", dither: "bayer" },
};

export const EXPORT_PRESET_EXT: Record<ExportPresetId, string> = {
  shareable: "mp4",
  mkv_h264: "mkv",
  lossless: "mkv",
  av1: "mkv",
  prores: "mov",
  png_seq: "",
  png16_seq: "",
};

export function formatDuration(sec: number): string {
  const m = Math.floor(sec / 60);
  const s = sec - m * 60;
  return `${m}:${s.toFixed(1).padStart(4, "0")}`;
}

export function basename(p: string): string {
  return p.split(/[/\\]/).pop() ?? p;
}
