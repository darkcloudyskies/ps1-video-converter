import { useMemo, useState } from "react";
import { Film, Volume2 } from "lucide-react";
import type { DiscSummary } from "../types";
import { formatDuration } from "../types";

interface Props {
  disc: DiscSummary | null;
  selectedVideoId: number | null;
  selectedAudioId: number | null;
  onSelectVideo: (id: number) => void;
  onSelectAudio: (id: number) => void;
}

export function StreamBrowser({
  disc,
  selectedVideoId,
  selectedAudioId,
  onSelectVideo,
  onSelectAudio,
}: Props) {
  const [tab, setTab] = useState<"video" | "audio">("video");
  const [query, setQuery] = useState("");

  const videos = useMemo(() => {
    if (!disc) return [];
    const q = query.trim().toLowerCase();
    return disc.video_streams.filter(
      (v) =>
        !q ||
        (v.iso_path ?? "").toLowerCase().includes(q) ||
        `#${v.id}`.includes(q) ||
        `${v.width}x${v.height}`.includes(q)
    );
  }, [disc, query]);

  const audios = useMemo(() => {
    if (!disc) return [];
    const q = query.trim().toLowerCase();
    return disc.audio_streams.filter(
      (a) =>
        !q ||
        (a.iso_path ?? "").toLowerCase().includes(q) ||
        `#${a.id}`.includes(q)
    );
  }, [disc, query]);

  return (
    <aside className="sidebar">
      <div className="browser-controls">
        <div className="tab-row">
          <button
            className={`btn sm ${tab === "video" ? "active" : ""}`}
            onClick={() => setTab("video")}
          >
            <Film size={12} /> Videos ({disc?.video_streams.length ?? 0})
          </button>
          <button
            className={`btn sm ${tab === "audio" ? "active" : ""}`}
            onClick={() => setTab("audio")}
          >
            <Volume2 size={12} /> Audio ({disc?.audio_streams.length ?? 0})
          </button>
        </div>
        <input
          className="search-input"
          placeholder="Filter streams..."
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
      </div>

      <div className="stream-list">
        {!disc && (
          <div style={{ padding: 12, color: "var(--muted)", fontSize: 12 }}>
            No disc loaded.
          </div>
        )}

        {disc && tab === "video" &&
          videos.map((v) => (
            <button
              key={v.id}
              className={`stream-item ${selectedVideoId === v.id ? "selected" : ""}`}
              onClick={() => onSelectVideo(v.id)}
            >
              <div className="stream-item-top">
                <span className="stream-path" title={v.iso_path ?? `Stream #${v.id}`}>
                  {v.iso_path ?? `Video #${v.id}`}
                </span>
                <span className="pill">v{v.version}</span>
              </div>
              <div className="stream-sub">
                <span>{v.width}×{v.height}</span>
                <span>{v.frame_count}f</span>
                <span>{formatDuration(v.duration_sec_2x)}</span>
                {v.associated_audio_ids.length > 0 && <span>♪</span>}
              </div>
            </button>
          ))}

        {disc && tab === "audio" &&
          audios.map((a) => (
            <button
              key={a.id}
              className={`stream-item ${selectedAudioId === a.id ? "selected" : ""}`}
              onClick={() => onSelectAudio(a.id)}
            >
              <div className="stream-item-top">
                <span className="stream-path" title={a.iso_path ?? `Audio #${a.id}`}>
                  {a.iso_path ?? `Audio #${a.id}`}
                </span>
                <span className="pill">{a.coding.bits_per_sample}b</span>
              </div>
              <div className="stream-sub">
                <span>{(a.coding.sample_rate / 1000).toFixed(1)} kHz</span>
                <span>{a.coding.stereo ? "stereo" : "mono"}</span>
                <span>{formatDuration(a.duration_sec_2x)}</span>
              </div>
            </button>
          ))}
      </div>
    </aside>
  );
}
