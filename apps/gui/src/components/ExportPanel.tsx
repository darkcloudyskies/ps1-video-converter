import { useState } from "react";
import { Download, FolderOutput, Music, Trash2 } from "lucide-react";
import type {
  AspectId,
  ChromaId,
  DeblockId,
  DiscSummary,
  DitherId,
  EnhancePresetId,
  EnhanceSettings,
  ExportPresetId,
  ExportProgressEvent,
  IdctModeId,
  VideoStreamDto,
  XaAudioStreamDto,
} from "../types";
import { ENHANCE_PRESETS } from "../types";

interface Props {
  disc: DiscSummary | null;
  video: VideoStreamDto | null;
  audio: XaAudioStreamDto | null;
  enhance: EnhanceSettings;
  speed: "2x" | "1x";
  exportPreset: ExportPresetId;
  audioChoice: number | null;
  jobs: ExportProgressEvent[];
  onChangeEnhance: (next: EnhanceSettings) => void;
  onChangeSpeed: (s: "2x" | "1x") => void;
  onChangeExportPreset: (p: ExportPresetId) => void;
  onChangeAudioChoice: (id: number | null) => void;
  onExportSelected: () => void;
  onExportAll: () => void;
  onExtractAudio: (resample48k: boolean, dither: boolean, float32: boolean) => void;
  onClearFinished: () => void;
}

export function ExportPanel({
  disc,
  video,
  audio,
  enhance,
  speed,
  exportPreset,
  audioChoice,
  jobs,
  onChangeEnhance,
  onChangeSpeed,
  onChangeExportPreset,
  onChangeAudioChoice,
  onExportSelected,
  onExportAll,
  onExtractAudio,
  onClearFinished,
}: Props) {
  const [resample48k, setResample48k] = useState(false);
  const [ditherAudio, setDitherAudio] = useState(true);
  const [float32, setFloat32] = useState(false);

  const applyPreset = (p: EnhancePresetId) => {
    onChangeEnhance({ ...ENHANCE_PRESETS[p], aspect: enhance.aspect });
  };

  return (
    <aside className="sidebar right">
      <div className="section">
        <h3 className="section-title">Restoration Pipeline</h3>
        <div className="field">
          <label>Preset</label>
          <select
            value={enhance.preset}
            onChange={(e) => applyPreset(e.target.value as EnhancePresetId)}
          >
            <option value="restored">Restored (Recommended)</option>
            <option value="strong">Strong Deblock</option>
            <option value="fidelity">Fidelity (No Deblock)</option>
            <option value="off">Off (Raw PS1 HW)</option>
          </select>
        </div>

        <div className="grid-2">
          <div className="field">
            <label>IDCT</label>
            <select
              value={enhance.idct_mode}
              onChange={(e) =>
                onChangeEnhance({ ...enhance, idct_mode: e.target.value as IdctModeId })
              }
            >
              <option value="analytical">Analytical IEEE</option>
              <option value="hardware">PS1 Hardware</option>
            </select>
          </div>
          <div className="field">
            <label>Deblock + POCS</label>
            <select
              value={enhance.deblock}
              onChange={(e) =>
                onChangeEnhance({ ...enhance, deblock: e.target.value as DeblockId })
              }
            >
              <option value="off">Off</option>
              <option value="subtle">Subtle</option>
              <option value="standard">Standard</option>
              <option value="strong">Strong</option>
            </select>
          </div>
        </div>

        <div className="grid-2">
          <div className="field">
            <label>Chroma</label>
            <select
              value={enhance.chroma}
              onChange={(e) =>
                onChangeEnhance({ ...enhance, chroma: e.target.value as ChromaId })
              }
            >
              <option value="luma_guided">Luma-Guided</option>
              <option value="bicubic">Bicubic</option>
              <option value="bilinear">Bilinear</option>
              <option value="nearest">Nearest</option>
            </select>
          </div>
          <div className="field">
            <label>Dither</label>
            <select
              value={enhance.dither}
              onChange={(e) =>
                onChangeEnhance({ ...enhance, dither: e.target.value as DitherId })
              }
            >
              <option value="bayer">Bayer 8×8</option>
              <option value="error_diffusion">Error Diffusion</option>
              <option value="none">None</option>
            </select>
          </div>
        </div>

        <div className="grid-2">
          <div className="field">
            <label>Aspect Ratio</label>
            <select
              value={enhance.aspect}
              onChange={(e) =>
                onChangeEnhance({ ...enhance, aspect: e.target.value as AspectId })
              }
            >
              <option value="square">Square (1:1)</option>
              <option value="ntsc_crt">NTSC CRT (10:11)</option>
              <option value="pal_crt">PAL CRT (12:11)</option>
              <option value="force_4x3">Force 4:3 DAR</option>
            </select>
          </div>
          <div className="field">
            <label>Disc Speed</label>
            <select
              value={speed}
              onChange={(e) => onChangeSpeed(e.target.value as "2x" | "1x")}
            >
              <option value="2x">2× (150 sec/s)</option>
              <option value="1x">1× (75 sec/s)</option>
            </select>
          </div>
        </div>
      </div>

      <div className="section">
        <h3 className="section-title">Video Export</h3>
        <div className="field">
          <label>Output Format</label>
          <select
            value={exportPreset}
            onChange={(e) => onChangeExportPreset(e.target.value as ExportPresetId)}
          >
            <option value="shareable">Shareable MP4 (H.264 + 48k AAC)</option>
            <option value="mkv_h264">High-Quality MKV (10-bit 4:4:4 + FLAC)</option>
            <option value="lossless">Archival Lossless (FFV1 10-bit + FLAC)</option>
            <option value="av1">Modern AV1 (10-bit + 48k Opus)</option>
            <option value="prores">Editing MOV (ProRes 422 HQ + 24b PCM)</option>
            <option value="png_seq">PNG Image Sequence (8-bit)</option>
            <option value="png16_seq">PNG Image Sequence (16-bit)</option>
          </select>
        </div>

        {disc && video && (
          <div className="field">
            <label>Audio Track</label>
            <select
              value={audioChoice === null ? "none" : String(audioChoice)}
              onChange={(e) =>
                onChangeAudioChoice(e.target.value === "none" ? null : Number(e.target.value))
              }
            >
              <option value="none">No Audio</option>
              {disc.audio_streams.map((a) => (
                <option key={a.id} value={String(a.id)}>
                  #{a.id} {a.iso_path ?? "XA"} ({(a.coding.sample_rate / 1000).toFixed(1)} kHz)
                </option>
              ))}
            </select>
          </div>
        )}

        <button className="btn primary" disabled={!video} onClick={onExportSelected}>
          <Download size={14} /> Export Selected Video
        </button>
        <button
          className="btn"
          disabled={!disc || disc.video_streams.length === 0}
          onClick={onExportAll}
        >
          <FolderOutput size={14} /> Export All Videos
        </button>
      </div>

      {audio && (
        <div className="section">
          <h3 className="section-title">Audio Extraction (WAV)</h3>
          <label className="check-row">
            <input
              type="checkbox"
              checked={resample48k}
              onChange={(e) => setResample48k(e.target.checked)}
            />
            Resample to 48 kHz (sinc)
          </label>
          <label className="check-row">
            <input
              type="checkbox"
              checked={ditherAudio}
              onChange={(e) => setDitherAudio(e.target.checked)}
            />
            TPDF dither (16-bit)
          </label>
          <label className="check-row">
            <input
              type="checkbox"
              checked={float32}
              onChange={(e) => setFloat32(e.target.checked)}
            />
            32-bit IEEE Float WAV
          </label>
          <button
            className="btn"
            onClick={() => onExtractAudio(resample48k, ditherAudio, float32)}
          >
            <Music size={14} /> Extract Audio #{audio.id}
          </button>
        </div>
      )}

      <div className="section">
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
          <h3 className="section-title">Export Queue ({jobs.length})</h3>
          {jobs.some((j) => j.status !== "running") && (
            <button className="btn sm" onClick={onClearFinished} title="Clear finished jobs">
              <Trash2 size={11} />
            </button>
          )}
        </div>
        {jobs.length === 0 && (
          <div style={{ color: "var(--muted)", fontSize: 11.5 }}>No active export jobs.</div>
        )}
        {jobs.map((j) => {
          const pct = j.total_frames > 0 ? Math.min(100, (j.frames_done / j.total_frames) * 100) : 0;
          return (
            <div key={j.job_id} className="job-card">
              <div style={{ display: "flex", justifyContent: "space-between", gap: 6 }}>
                <span className="stream-path">{j.label}</span>
                <span className="mono">
                  {j.status === "done" ? "Done" : j.status === "error" ? "Error" : `${Math.round(pct)}%`}
                </span>
              </div>
              <div className="progress-bar">
                <div
                  className={`progress-fill ${j.status === "done" ? "done" : j.status === "error" ? "error" : ""}`}
                  style={{ width: `${j.status === "done" ? 100 : pct}%` }}
                />
              </div>
              {j.error && <div style={{ color: "var(--err)", fontSize: 10.5 }}>{j.error}</div>}
            </div>
          );
        })}
      </div>
    </aside>
  );
}
