import { invoke } from "@tauri-apps/api/core";
import type {
  DiscSummary,
  EnhanceSettings,
  EnvStatus,
  ExportPresetId,
  FrameMetricsDto,
} from "./types";

export function checkEnvironment(): Promise<EnvStatus> {
  return invoke<EnvStatus>("check_environment");
}

export function openDisc(path: string): Promise<DiscSummary> {
  return invoke<DiscSummary>("open_disc", { path });
}

export async function renderFrameRgba(
  videoId: number,
  frameIdx: number,
  mode: "raw" | "enhanced",
  enhance: EnhanceSettings
): Promise<Uint8ClampedArray<ArrayBuffer>> {
  const buf = await invoke<ArrayBuffer>("render_frame_rgba", {
    videoId,
    frameIdx,
    mode,
    enhance,
  });
  return new Uint8ClampedArray(buf);
}

export async function renderFramePairRgba(
  videoId: number,
  frameIdx: number,
  enhance: EnhanceSettings
): Promise<{
  raw: Uint8ClampedArray<ArrayBuffer>;
  enh: Uint8ClampedArray<ArrayBuffer>;
}> {
  const buf = await invoke<ArrayBuffer>("render_frame_rgba", {
    videoId,
    frameIdx,
    mode: "both",
    enhance,
  });
  const half = buf.byteLength / 2;
  return {
    raw: new Uint8ClampedArray(buf, 0, half),
    enh: new Uint8ClampedArray(buf, half, half),
  };
}

export function getFrameMetrics(
  videoId: number,
  frameIdx: number,
  enhance: EnhanceSettings
): Promise<FrameMetricsDto> {
  return invoke<FrameMetricsDto>("get_frame_metrics", {
    videoId,
    frameIdx,
    enhance,
  });
}

export async function renderAudioPreviewUrl(
  audioId: number,
  maxSeconds = 30
): Promise<string> {
  const buf = await invoke<ArrayBuffer>("render_audio_preview_wav", {
    audioId,
    maxSeconds,
  });
  const blob = new Blob([buf], { type: "audio/wav" });
  return URL.createObjectURL(blob);
}

export function startExport(req: {
  video_id: number;
  audio_id: number | null;
  output_path: string;
  preset: ExportPresetId;
  speed: "2x" | "1x";
  enhance: EnhanceSettings;
}): Promise<number> {
  return invoke<number>("start_export", { req });
}

export function startAudioExtract(req: {
  audio_id: number;
  output_path: string;
  resample_hz: number | null;
  dither: boolean;
  float32: boolean;
}): Promise<number> {
  return invoke<number>("start_audio_extract", { req });
}
