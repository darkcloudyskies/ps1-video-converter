import { useCallback, useEffect, useRef, useState } from "react";
import {
  ChevronLeft,
  ChevronRight,
  Film,
  Pause,
  Play,
  Volume2,
  VolumeX,
} from "lucide-react";
import {
  getFrameMetrics,
  renderAudioPreviewUrl,
  renderFramePairRgba,
  renderFrameRgba,
} from "../api";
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

interface FrameBuffers {
  raw: Uint8ClampedArray<ArrayBuffer> | null;
  enh: Uint8ClampedArray<ArrayBuffer> | null;
}

interface PendingFetchReq {
  videoId: number;
  frameIdx: number;
  mode: ViewMode;
  enhance: EnhanceSettings;
}

async function fetchFrame(
  videoId: number,
  idx: number,
  mode: ViewMode,
  enhance: EnhanceSettings
): Promise<FrameBuffers> {
  if (mode === "split") {
    return renderFramePairRgba(videoId, idx, enhance);
  }
  if (mode === "raw") {
    const raw = await renderFrameRgba(videoId, idx, "raw", enhance);
    return { raw, enh: null };
  }
  const enh = await renderFrameRgba(videoId, idx, "enhanced", enhance);
  return { raw: null, enh };
}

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
  const videoRef = useRef<VideoStreamDto | null>(video);
  const enhanceRef = useRef<EnhanceSettings>(enhance);
  const viewModeRef = useRef<ViewMode>(viewMode);
  const frameIdxRef = useRef<number>(frameIdx);
  const wipeRef = useRef<number>(wipe);
  const playingRef = useRef<boolean>(playing);

  const inFlightRef = useRef(false);
  const pendingReqRef = useRef<PendingFetchReq | null>(null);

  videoRef.current = video;
  enhanceRef.current = enhance;
  viewModeRef.current = viewMode;
  frameIdxRef.current = frameIdx;
  wipeRef.current = wipe;
  playingRef.current = playing;

  const baseFps =
    video && video.duration_sec_2x > 0 && video.frame_count > 0
      ? video.frame_count / video.duration_sec_2x
      : 15;
  const fps = speed === "1x" ? baseFps / 2 : baseFps;

  // Reset stage state when switching videos
  useEffect(() => {
    setFrameIdx(0);
    frameIdxRef.current = 0;
    setPlaying(false);
    setMetrics(null);
    rawBufRef.current = null;
    enhBufRef.current = null;
    pendingReqRef.current = null;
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

  // Draw helper (direct putImageData without allocating a temporary canvas)
  const drawComposite = useCallback(() => {
    const canvas = canvasRef.current;
    const curVideo = videoRef.current;
    if (!canvas || !curVideo) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const w = curVideo.width;
    const h = curVideo.height;
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }

    const mode = viewModeRef.current;
    const raw = rawBufRef.current;
    const enh = enhBufRef.current;
    if (mode === "raw" && raw) {
      ctx.putImageData(new ImageData(raw, w, h), 0, 0);
    } else if (mode === "enhanced" && enh) {
      ctx.putImageData(new ImageData(enh, w, h), 0, 0);
    } else if (enh && raw) {
      const splitX = Math.max(0, Math.min(w, Math.round(w * wipeRef.current)));
      ctx.putImageData(new ImageData(enh, w, h), 0, 0);
      if (splitX > 0) {
        ctx.putImageData(new ImageData(raw, w, h), 0, 0, 0, 0, splitX, h);
      }
    } else if (enh) {
      ctx.putImageData(new ImageData(enh, w, h), 0, 0);
    } else if (raw) {
      ctx.putImageData(new ImageData(raw, w, h), 0, 0);
    }
  }, []);

  // Latest-wins single-in-flight coalescer for paused scrubbing / settings edits
  const pumpPausedFetch = useCallback(() => {
    if (inFlightRef.current) return;
    const req = pendingReqRef.current;
    if (!req) return;
    pendingReqRef.current = null;
    inFlightRef.current = true;

    fetchFrame(req.videoId, req.frameIdx, req.mode, req.enhance)
      .then((res) => {
        if (playingRef.current) return;
        if (videoRef.current?.id !== req.videoId) return;
        // Skip applying stale results if a newer request is already waiting
        if (pendingReqRef.current) return;
        if (res.raw) rawBufRef.current = res.raw;
        if (res.enh) enhBufRef.current = res.enh;
        drawComposite();
      })
      .catch(() => {})
      .finally(() => {
        inFlightRef.current = false;
        if (!playingRef.current && pendingReqRef.current) {
          pumpPausedFetch();
        }
      });
  }, [drawComposite]);

  // Backpressure-driven prefetched playback loop
  useEffect(() => {
    if (!playing || !video) return;
    let cancelled = false;
    const activeVideo = video;
    const curFps =
      activeVideo.duration_sec_2x > 0 && activeVideo.frame_count > 0
        ? (activeVideo.frame_count / activeVideo.duration_sec_2x) * (speed === "1x" ? 0.5 : 1)
        : speed === "1x"
          ? 7.5
          : 15;

    (async () => {
      let cur = frameIdxRef.current;
      if (cur >= activeVideo.frame_count - 1) {
        cur = 0;
      }
      let playStartMs = performance.now();
      let startFrame = cur;
      let pending = fetchFrame(
        activeVideo.id,
        cur,
        viewModeRef.current,
        enhanceRef.current
      );

      while (!cancelled) {
        const res = await pending;
        if (cancelled) break;
        if (res.raw) rawBufRef.current = res.raw;
        if (res.enh) enhBufRef.current = res.enh;
        frameIdxRef.current = cur;
        setFrameIdx(cur);
        drawComposite();

        const next = cur + 1;
        if (next >= activeVideo.frame_count) {
          setPlaying(false);
          break;
        }

        // Prefetch the next frame while waiting for its target presentation time
        pending = fetchFrame(
          activeVideo.id,
          next,
          viewModeRef.current,
          enhanceRef.current
        );

        const targetMs = playStartMs + ((next - startFrame) * 1000) / curFps;
        const waitMs = targetMs - performance.now();
        if (waitMs > 1) {
          await new Promise<void>((resolve) => window.setTimeout(resolve, waitMs));
        } else if (waitMs < -250) {
          playStartMs = performance.now();
          startFrame = next;
        }
        cur = next;
      }
    })().catch(() => {
      if (!cancelled) setPlaying(false);
    });

    return () => {
      cancelled = true;
    };
  }, [playing, video?.id, speed, drawComposite]);

  // Fetch frame when paused (scrubbing, stepping, settings, or viewMode changes)
  useEffect(() => {
    if (!video || playingRef.current) return;
    pendingReqRef.current = {
      videoId: video.id,
      frameIdx,
      mode: viewMode,
      enhance,
    };
    pumpPausedFetch();
  }, [video?.id, frameIdx, enhance, viewMode, pumpPausedFetch]);

  // Debounced frame quality metrics when paused
  useEffect(() => {
    if (!video || playing) return;
    let cancelled = false;
    const timer = window.setTimeout(() => {
      getFrameMetrics(video.id, frameIdx, enhance)
        .then((m) => {
          if (!cancelled) setMetrics(m);
        })
        .catch(() => {});
    }, 150);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [video?.id, frameIdx, enhance, playing]);

  useEffect(() => {
    drawComposite();
  }, [wipe, viewMode, drawComposite]);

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

  const curTimeSec = fps > 0 ? frameIdx / fps : 0;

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
