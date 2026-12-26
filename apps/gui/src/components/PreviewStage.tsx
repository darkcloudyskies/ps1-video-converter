import { useEffect, useRef, useState } from "react";
import {
  ChevronLeft,
  ChevronRight,
  Film,
  Pause,
  Play,
  Volume2,
  VolumeX,
} from "lucide-react";
import { getFrameMetrics, renderAudioPreviewUrl, renderFrameRgba } from "../api";
import type {
  EnhanceSettings,
  FrameMetricsDto,
  VideoStreamDto,
  XaAudioStreamDto,
} from "../types";
import { formatDuration } from "../types";

interface Props {
  video: VideoStreamDto | null;
  audio: XaAudioStreamDto | null;
  enhance: EnhanceSettings;
  speed: "2x" | "1x";
  onOpenDisc: () => void;
}

type ViewMode = "split" | "enhanced" | "raw";
type ZoomMode = "fit" | 1 | 2;

export function PreviewStage({ video, audio, enhance, speed, onOpenDisc }: Props) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const frameBoxRef = useRef<HTMLDivElement | null>(null);
  const audioRef = useRef<HTMLAudioElement | null>(null);

  const [frameIdx, setFrameIdx] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [viewMode, setViewMode] = useState<ViewMode>("split");
  const [zoom, setZoom] = useState<ZoomMode>("fit");
  const [wipe, setWipe] = useState(0.5);
  const [dragging, setDragging] = useState(false);
  const [metrics, setMetrics] = useState<FrameMetricsDto | null>(null);
  const [audioUrl, setAudioUrl] = useState<string | null>(null);
  const [audioPlaying, setAudioPlaying] = useState(false);

  const rawBufRef = useRef<Uint8ClampedArray<ArrayBuffer> | null>(null);
  const enhBufRef = useRef<Uint8ClampedArray<ArrayBuffer> | null>(null);

  useEffect(() => {
    setFrameIdx(0);
    setPlaying(false);
    setMetrics(null);
  }, [video?.id]);

  // Manage audio preview object URL
  useEffect(() => {
    let cancelled = false;
    setAudioPlaying(false);
    setAudioUrl((prev) => {
      if (prev) URL.revokeObjectURL(prev);
      return null;
    });
    if (!audio) return;
    renderAudioPreviewUrl(audio.id, 30)
      .then((url) => {
        if (cancelled) {
          URL.revokeObjectURL(url);
        } else {
          setAudioUrl(url);
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [audio?.id]);

  // Playback timer (~15 fps typical for PS1 STR)
  useEffect(() => {
    if (!playing || !video) return;
    const ms = speed === "1x" ? 133 : 67;
    const id = window.setInterval(() => {
      setFrameIdx((prev) => {
        if (prev + 1 >= video.frame_count) {
          setPlaying(false);
          return prev;
        }
        return prev + 1;
      });
    }, ms);
    return () => window.clearInterval(id);
  }, [playing, video, speed]);

  // Draw helper
  const drawComposite = () => {
    const canvas = canvasRef.current;
    if (!canvas || !video) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const w = video.width;
    const h = video.height;
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }

    const raw = rawBufRef.current;
    const enh = enhBufRef.current;
    if (viewMode === "raw" && raw) {
      ctx.putImageData(new ImageData(raw, w, h), 0, 0);
    } else if (viewMode === "enhanced" && enh) {
      ctx.putImageData(new ImageData(enh, w, h), 0, 0);
    } else if (enh && raw) {
      const splitX = Math.max(0, Math.min(w, Math.round(w * wipe)));
      ctx.putImageData(new ImageData(enh, w, h), 0, 0);
      if (splitX > 0) {
        const tmp = document.createElement("canvas");
        tmp.width = w;
        tmp.height = h;
        const tctx = tmp.getContext("2d");
        if (tctx) {
          tctx.putImageData(new ImageData(raw, w, h), 0, 0);
          ctx.drawImage(tmp, 0, 0, splitX, h, 0, 0, splitX, h);
        }
      }
    } else if (enh) {
      ctx.putImageData(new ImageData(enh, w, h), 0, 0);
    } else if (raw) {
      ctx.putImageData(new ImageData(raw, w, h), 0, 0);
    }
  };

  // Fetch decoded frames when video, frameIdx, or enhance settings change
  useEffect(() => {
    if (!video) return;
    let cancelled = false;
    (async () => {
      const needRaw = viewMode === "raw" || viewMode === "split";
      const needEnh = viewMode === "enhanced" || viewMode === "split";
      const [raw, enh] = await Promise.all([
        needRaw ? renderFrameRgba(video.id, frameIdx, "raw", enhance) : Promise.resolve(null),
        needEnh ? renderFrameRgba(video.id, frameIdx, "enhanced", enhance) : Promise.resolve(null),
      ]);
      if (cancelled) return;
      if (raw) rawBufRef.current = raw;
      if (enh) enhBufRef.current = enh;
      drawComposite();
    })().catch(() => {});

    if (!playing) {
      getFrameMetrics(video.id, frameIdx, enhance)
        .then((m) => {
          if (!cancelled) setMetrics(m);
        })
        .catch(() => {});
    }
    return () => {
      cancelled = true;
    };
  }, [video?.id, frameIdx, enhance, viewMode, playing]);

  useEffect(() => {
    drawComposite();
  }, [wipe, viewMode]);

  // Drag wipe handle
  useEffect(() => {
    if (!dragging) return;
    const onMove = (e: MouseEvent) => {
      const box = frameBoxRef.current;
      if (!box) return;
      const rect = box.getBoundingClientRect();
      setWipe(Math.max(0.02, Math.min(0.98, (e.clientX - rect.left) / rect.width)));
    };
    const onUp = () => setDragging(false);
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
    return () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
  }, [dragging]);

  if (!video) {
    return (
      <section className="stage">
        <div className="viewport">
          <div className="empty-state">
            <Film size={36} color="#38bdf8" />
            <h2>Open a PlayStation 1 Disc Image</h2>
            <p>
              Select a <code>.cue</code> or <code>.bin</code> image to inspect STR video and XA
              audio streams, compare raw vs MDEC-restored quality live, and export modern VFR files.
            </p>
            <button className="btn primary" onClick={onOpenDisc}>
              Open BIN / CUE
            </button>
          </div>
        </div>
      </section>
    );
  }

  const displayStyle =
    zoom === "fit"
      ? { width: "min(100%, 720px)", height: "auto", aspectRatio: `${video.width} / ${video.height}` }
      : { width: video.width * zoom, height: video.height * zoom };

  const blockDrop =
    metrics && metrics.blockiness_raw > 0
      ? ((metrics.blockiness_raw - metrics.blockiness_enh) / metrics.blockiness_raw) * 100
      : 0;

  const curTimeSec = (frameIdx / (speed === "1x" ? 7.5 : 15));

  return (
    <section className="stage">
      <div className="stage-toolbar">
        <div className="btn-group">
          {(["split", "enhanced", "raw"] as ViewMode[]).map((m) => (
            <button
              key={m}
              className={`btn sm ${viewMode === m ? "active" : ""}`}
              onClick={() => setViewMode(m)}
            >
              {m === "split" ? "Split Wipe" : m === "enhanced" ? "Restored" : "Raw PS1"}
            </button>
          ))}
        </div>

        <span className="mono" style={{ color: "var(--muted)", fontSize: 11.5 }}>
          {video.iso_path ?? `Video #${video.id}`} • {video.width}×{video.height} • STR v{video.version}
        </span>

        <div className="btn-group">
          {(["fit", 1, 2] as ZoomMode[]).map((z) => (
            <button
              key={String(z)}
              className={`btn sm ${zoom === z ? "active" : ""}`}
              onClick={() => setZoom(z)}
            >
              {z === "fit" ? "Fit" : `${z}×`}
            </button>
          ))}
        </div>
      </div>

      <div className="viewport">
        <div ref={frameBoxRef} className="canvas-frame" style={displayStyle}>
          <canvas ref={canvasRef} style={{ width: "100%", height: "100%" }} />
          {viewMode === "split" && (
            <>
              <div className="wipe-label left">RAW</div>
              <div className="wipe-label right">RESTORED</div>
              <div
                className="wipe-handle"
                style={{ left: `${wipe * 100}%` }}
                onMouseDown={() => setDragging(true)}
              >
                <div className="wipe-knob">↔</div>
              </div>
            </>
          )}
        </div>
      </div>

      <div className="transport">
        <div className="transport-row">
          <button
            className="btn sm"
            onClick={() => {
              setPlaying(false);
              setFrameIdx((i) => Math.max(0, i - 1));
            }}
          >
            <ChevronLeft size={14} />
          </button>
          <button className="btn sm active" onClick={() => setPlaying((p) => !p)}>
            {playing ? <Pause size={13} /> : <Play size={13} />}
          </button>
          <button
            className="btn sm"
            onClick={() => {
              setPlaying(false);
              setFrameIdx((i) => Math.min(video.frame_count - 1, i + 1));
            }}
          >
            <ChevronRight size={14} />
          </button>

          <input
            className="scrubber"
            type="range"
            min={0}
            max={Math.max(0, video.frame_count - 1)}
            value={frameIdx}
            onChange={(e) => {
              setPlaying(false);
              setFrameIdx(Number(e.target.value));
            }}
          />

          <span className="mono" style={{ fontSize: 11.5, minWidth: 110, textAlign: "right" }}>
            {frameIdx + 1}/{video.frame_count} • {formatDuration(curTimeSec)}
          </span>

          {audioUrl && (
            <>
              <audio
                ref={audioRef}
                src={audioUrl}
                onEnded={() => setAudioPlaying(false)}
              />
              <button
                className={`btn sm ${audioPlaying ? "active" : ""}`}
                title="Preview first 30s of paired XA audio"
                onClick={() => {
                  const el = audioRef.current;
                  if (!el) return;
                  if (audioPlaying) {
                    el.pause();
                    el.currentTime = 0;
                    setAudioPlaying(false);
                  } else {
                    el.play().catch(() => {});
                    setAudioPlaying(true);
                  }
                }}
              >
                {audioPlaying ? <VolumeX size={13} /> : <Volume2 size={13} />}
                {audioPlaying ? "Stop" : "Audio"}
              </button>
            </>
          )}
        </div>

        <div className="telemetry">
          {metrics ? (
            <>
              <span>qscale <strong>{metrics.qscale}</strong></span>
              <span>
                Blockiness{" "}
                <strong>{metrics.blockiness_raw.toFixed(3)} → {metrics.blockiness_enh.toFixed(3)}</strong>{" "}
                <span className="good">({blockDrop >= 0 ? `-${blockDrop.toFixed(1)}%` : `+${(-blockDrop).toFixed(1)}%`})</span>
              </span>
              <span>
                PSNR <strong>{Number.isFinite(metrics.psnr) ? `${metrics.psnr.toFixed(2)} dB` : "∞"}</strong>
              </span>
              <span>
                POCS dev <strong>{metrics.pocs_dev.toFixed(5)}</strong>
              </span>
            </>
          ) : (
            <span>Move scrubber or pause playback to inspect frame metrics</span>
          )}
        </div>
      </div>
    </section>
  );
}
