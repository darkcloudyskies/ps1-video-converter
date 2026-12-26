import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open, save } from "@tauri-apps/plugin-dialog";
import {
  checkEnvironment,
  openDisc,
  startAudioExtract,
  startExport,
} from "./api";
import { ExportPanel } from "./components/ExportPanel";
import { HeaderBar } from "./components/HeaderBar";
import { PreviewStage } from "./components/PreviewStage";
import { SectorMap } from "./components/SectorMap";
import { StreamBrowser } from "./components/StreamBrowser";
import type {
  DiscSummary,
  EnhanceSettings,
  EnvStatus,
  ExportPresetId,
  ExportProgressEvent,
} from "./types";
import { ENHANCE_PRESETS, EXPORT_PRESET_EXT } from "./types";

function defaultStreamName(isoPath: string | null, fallback: string): string {
  if (!isoPath) return fallback;
  const base = isoPath.split("/").pop() ?? fallback;
  return base.replace(/\.[^.]+$/, "");
}

export default function App() {
  const [env, setEnv] = useState<EnvStatus | null>(null);
  const [disc, setDisc] = useState<DiscSummary | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const [selectedVideoId, setSelectedVideoId] = useState<number | null>(null);
  const [selectedAudioId, setSelectedAudioId] = useState<number | null>(null);
  const [audioChoice, setAudioChoice] = useState<number | null>(null);

  const [enhance, setEnhance] = useState<EnhanceSettings>({
    ...ENHANCE_PRESETS.restored,
    aspect: "square",
  });
  const [speed, setSpeed] = useState<"2x" | "1x">("2x");
  const [exportPreset, setExportPreset] = useState<ExportPresetId>("shareable");
  const [jobs, setJobs] = useState<ExportProgressEvent[]>([]);

  const loadDiscPath = useCallback(async (path: string) => {
    setLoading(true);
    setError(null);
    try {
      const summary = await openDisc(path);
      setDisc(summary);
      if (summary.video_streams.length > 0) {
        const first = summary.video_streams[0];
        setSelectedVideoId(first.id);
        const paired = first.associated_audio_ids[0] ?? null;
        setAudioChoice(paired);
        setSelectedAudioId(paired);
      } else {
        setSelectedVideoId(null);
        setAudioChoice(null);
        setSelectedAudioId(summary.audio_streams[0]?.id ?? null);
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    checkEnvironment().then(setEnv).catch(() => {});

    const unlistenProgress = listen<ExportProgressEvent>("export-progress", (event) => {
      const ev = event.payload;
      setJobs((prev) => {
        const idx = prev.findIndex((j) => j.job_id === ev.job_id);
        if (idx === -1) return [ev, ...prev];
        const copy = [...prev];
        copy[idx] = ev;
        return copy;
      });
    });

    const unlistenDrop = getCurrentWindow().onDragDropEvent((event) => {
      if (event.payload.type === "drop") {
        const path = event.payload.paths.find((p) =>
          /\.(cue|bin|iso|img)$/i.test(p)
        );
        if (path) void loadDiscPath(path);
      }
    });

    return () => {
      unlistenProgress.then((fn) => fn());
      unlistenDrop.then((fn) => fn());
    };
  }, [loadDiscPath]);

  const handleOpenDialog = async () => {
    const selected = await open({
      multiple: false,
      filters: [{ name: "PS1 Disc Image", extensions: ["cue", "bin", "iso", "img"] }],
    });
    if (typeof selected === "string") {
      await loadDiscPath(selected);
    }
  };

  const handleSelectVideo = (id: number) => {
    setSelectedVideoId(id);
    const v = disc?.video_streams.find((s) => s.id === id);
    const paired = v?.associated_audio_ids[0] ?? null;
    setAudioChoice(paired);
    if (paired !== null) setSelectedAudioId(paired);
  };

  const selectedVideo =
    disc?.video_streams.find((v) => v.id === selectedVideoId) ?? null;
  const selectedAudio =
    disc?.audio_streams.find((a) => a.id === (selectedAudioId ?? audioChoice)) ?? null;

  const handleExportSelected = async () => {
    if (!selectedVideo) return;
    const isSeq = exportPreset === "png_seq" || exportPreset === "png16_seq";
    const ext = EXPORT_PRESET_EXT[exportPreset];
    const stem = defaultStreamName(selectedVideo.iso_path, `video_${selectedVideo.id}`);
    const outPath = isSeq
      ? await open({ directory: true, title: "Choose PNG sequence output folder" })
      : await save({
          defaultPath: `${stem}.${ext}`,
          filters: [{ name: ext.toUpperCase(), extensions: [ext] }],
        });
    if (typeof outPath !== "string") return;
    try {
      await startExport({
        video_id: selectedVideo.id,
        audio_id: audioChoice,
        output_path: outPath,
        preset: exportPreset,
        speed,
        enhance,
      });
    } catch (e) {
      setError(String(e));
    }
  };

  const handleExportAll = async () => {
    if (!disc || disc.video_streams.length === 0) return;
    const dir = await open({ directory: true, title: "Choose batch export folder" });
    if (typeof dir !== "string") return;
    const isSeq = exportPreset === "png_seq" || exportPreset === "png16_seq";
    const ext = EXPORT_PRESET_EXT[exportPreset];
    for (const v of disc.video_streams) {
      const stem = defaultStreamName(v.iso_path, `video_${String(v.id).padStart(3, "0")}`);
      const target = isSeq ? `${dir}/${stem}` : `${dir}/${stem}.${ext}`;
      try {
        await startExport({
          video_id: v.id,
          audio_id: v.associated_audio_ids[0] ?? null,
          output_path: target,
          preset: exportPreset,
          speed,
          enhance,
        });
      } catch (e) {
        setError(String(e));
      }
    }
  };

  const handleExtractAudio = async (
    resample48k: boolean,
    dither: boolean,
    float32: boolean
  ) => {
    if (!selectedAudio) return;
    const stem = defaultStreamName(selectedAudio.iso_path, `audio_${selectedAudio.id}`);
    const outPath = await save({
      defaultPath: `${stem}.wav`,
      filters: [{ name: "WAV Audio", extensions: ["wav"] }],
    });
    if (typeof outPath !== "string") return;
    try {
      await startAudioExtract({
        audio_id: selectedAudio.id,
        output_path: outPath,
        resample_hz: resample48k ? 48000 : null,
        dither,
        float32,
      });
    } catch (e) {
      setError(String(e));
    }
  };

  return (
    <div className="app-shell">
      <HeaderBar
        disc={disc}
        env={env}
        loading={loading}
        onOpenDisc={handleOpenDialog}
      />

      {error && (
        <div className="error-toast">
          <span>{error}</span>
          <button className="btn sm" onClick={() => setError(null)}>Dismiss</button>
        </div>
      )}

      <main className="workspace">
        <StreamBrowser
          disc={disc}
          selectedVideoId={selectedVideoId}
          selectedAudioId={selectedAudioId}
          onSelectVideo={handleSelectVideo}
          onSelectAudio={(id) => setSelectedAudioId(id)}
        />

        <PreviewStage
          video={selectedVideo}
          audio={disc?.audio_streams.find((a) => a.id === audioChoice) ?? selectedAudio}
          enhance={enhance}
          speed={speed}
          onOpenDisc={handleOpenDialog}
        />

        <ExportPanel
          disc={disc}
          video={selectedVideo}
          audio={selectedAudio}
          enhance={enhance}
          speed={speed}
          exportPreset={exportPreset}
          audioChoice={audioChoice}
          jobs={jobs}
          onChangeEnhance={setEnhance}
          onChangeSpeed={setSpeed}
          onChangeExportPreset={setExportPreset}
          onChangeAudioChoice={setAudioChoice}
          onExportSelected={handleExportSelected}
          onExportAll={handleExportAll}
          onExtractAudio={handleExtractAudio}
          onClearFinished={() =>
            setJobs((prev) => prev.filter((j) => j.status === "running"))
          }
        />
      </main>

      <SectorMap
        disc={disc}
        selectedVideoId={selectedVideoId}
        selectedAudioId={selectedAudioId}
        onSelectVideo={handleSelectVideo}
        onSelectAudio={(id) => setSelectedAudioId(id)}
      />
    </div>
  );
}
