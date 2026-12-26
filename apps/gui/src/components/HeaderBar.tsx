import { FolderOpen, AlertTriangle, CheckCircle2, XCircle } from "lucide-react";
import type { DiscSummary, EnvStatus } from "../types";
import { basename } from "../types";

interface Props {
  disc: DiscSummary | null;
  env: EnvStatus | null;
  loading: boolean;
  onOpenDisc: () => void;
}

export function HeaderBar({ disc, env, loading, onOpenDisc }: Props) {
  const ffmpegOk = Boolean(env?.ffmpeg_version);
  return (
    <header className="header-bar">
      <div className="brand">
        <span className="brand-dot" />
        <span>PS1 Video Converter</span>
      </div>

      <button className="btn primary" onClick={onOpenDisc} disabled={loading}>
        <FolderOpen size={14} />
        {loading ? "Indexing..." : "Open BIN / CUE"}
      </button>

      {disc ? (
        <div className="disc-meta">
          <strong>{basename(disc.source_path)}</strong>
          <span className="mono">{disc.sector_count.toLocaleString()} sectors</span>
          <span>•</span>
          <span className="mono">
            {disc.video_streams.length}V / {disc.audio_streams.length}A
          </span>
          {disc.warnings.length > 0 && (
            <span className="badge warn" title={disc.warnings.join("\n")}>
              <AlertTriangle size={11} />
              {disc.warnings.length} warning{disc.warnings.length === 1 ? "" : "s"}
            </span>
          )}
        </div>
      ) : (
        <div className="disc-meta">Drop a .cue or .bin disc image anywhere to inspect</div>
      )}

      <div className="spacer" />

      {env && (
        <span
          className={`badge ${ffmpegOk ? "ok" : "err"}`}
          title={env.ffmpeg_version ?? "Install FFmpeg on PATH for MP4/MKV/AV1/ProRes export"}
        >
          {ffmpegOk ? <CheckCircle2 size={11} /> : <XCircle size={11} />}
          {ffmpegOk ? "FFmpeg Ready" : "FFmpeg Missing"}
        </span>
      )}
    </header>
  );
}
