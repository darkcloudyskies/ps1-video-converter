import { useEffect, useRef, useState } from "react";
import type { DiscSummary, SectorMapBin } from "../types";

interface Props {
  disc: DiscSummary | null;
  selectedVideoId: number | null;
  selectedAudioId: number | null;
  onSelectVideo: (id: number) => void;
  onSelectAudio: (id: number) => void;
}

const KIND_COLORS: Record<number, string> = {
  0: "#19202c", // empty
  1: "#3b485f", // ISO data
  2: "#34d399", // XA audio
  3: "#38bdf8", // STR video
};

const KIND_LABELS: Record<number, string> = {
  0: "Empty/Other",
  1: "ISO Data",
  2: "XA Audio",
  3: "STR Video",
};

export function SectorMap({
  disc,
  selectedVideoId,
  selectedAudioId,
  onSelectVideo,
  onSelectAudio,
}: Props) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [hover, setHover] = useState<{ x: number; bin: SectorMapBin } | null>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const width = Math.max(200, canvas.clientWidth);
    const height = 22;
    canvas.width = width;
    canvas.height = height;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    ctx.fillStyle = KIND_COLORS[0];
    ctx.fillRect(0, 0, width, height);
    if (!disc || disc.sector_map.length === 0) return;

    const bins = disc.sector_map;
    const bw = width / bins.length;
    for (let i = 0; i < bins.length; i++) {
      const b = bins[i];
      if (b.kind === 0) continue;
      ctx.fillStyle = KIND_COLORS[b.kind] ?? KIND_COLORS[0];
      ctx.fillRect(i * bw, 0, Math.max(1, bw), height);
    }

    // Highlight selected video or audio range
    const highlightRange = (start: number, end: number, color: string) => {
      const x0 = (start / disc.sector_count) * width;
      const x1 = (end / disc.sector_count) * width;
      ctx.strokeStyle = color;
      ctx.lineWidth = 2;
      ctx.strokeRect(x0, 1, Math.max(3, x1 - x0), height - 2);
    };

    const selA = disc.audio_streams.find((a) => a.id === selectedAudioId);
    if (selA) highlightRange(selA.start_sector, selA.end_sector, "#fff");
    const selV = disc.video_streams.find((v) => v.id === selectedVideoId);
    if (selV) highlightRange(selV.start_sector, selV.end_sector, "#fef08a");
  }, [disc, selectedVideoId, selectedAudioId]);

  const binFromEvent = (e: React.MouseEvent<HTMLCanvasElement>) => {
    if (!disc || !canvasRef.current || disc.sector_map.length === 0) return null;
    const rect = canvasRef.current.getBoundingClientRect();
    const rel = Math.max(0, Math.min(0.9999, (e.clientX - rect.left) / rect.width));
    const idx = Math.floor(rel * disc.sector_map.length);
    return { x: e.clientX - rect.left, bin: disc.sector_map[idx] };
  };

  return (
    <div className="sector-map-bar">
      {hover && (
        <div
          className="sector-tooltip"
          style={{ left: Math.max(14, Math.min(hover.x, window.innerWidth - 260)) }}
        >
          LBA {hover.bin.start_lba.toLocaleString()}–{hover.bin.end_lba.toLocaleString()} •{" "}
          {KIND_LABELS[hover.bin.kind]}
          {hover.bin.stream_id !== null ? ` #${hover.bin.stream_id}` : ""}
        </div>
      )}
      <div className="sector-map-head">
        <span>DISC SECTOR MAP</span>
        <div className="legend">
          <span><span className="legend-dot" style={{ background: KIND_COLORS[3] }} />Video</span>
          <span><span className="legend-dot" style={{ background: KIND_COLORS[2] }} />Audio</span>
          <span><span className="legend-dot" style={{ background: KIND_COLORS[1] }} />ISO Data</span>
        </div>
      </div>
      <canvas
        ref={canvasRef}
        className="sector-map-canvas"
        onMouseMove={(e) => setHover(binFromEvent(e))}
        onMouseLeave={() => setHover(null)}
        onClick={(e) => {
          const hit = binFromEvent(e);
          if (!hit || hit.bin.stream_id === null) return;
          if (hit.bin.kind === 3) onSelectVideo(hit.bin.stream_id);
          else if (hit.bin.kind === 2) onSelectAudio(hit.bin.stream_id);
        }}
      />
    </div>
  );
}
