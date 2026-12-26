# Project Plan: `ps1-video-converter`

## 1. Overview & Goals

`ps1-video-converter` is a modern, clean-room successor to `jPSXdec` for extracting and converting PlayStation 1 (PS1) audio and video from BIN/CUE disc images.

### Core Design Choices
- **Core engine**: Rust Cargo workspace (safe, fast, memory-mapped I/O, self-contained unit tests).
- **Desktop GUI**: **Tauri v2** with **React + TypeScript** frontend (replacing Java Swing and NetBeans forms).
- **Media encoding backend**: Managed **FFmpeg subprocess / Tauri sidecar** receiving uncompressed 10-bit planar YCbCr video + `f32`/`s24` PCM audio with exact rational VFR PTS timestamps over a lightweight pure-Rust EBML/Matroska stdin pipe. This avoids C-linking/`vcpkg`/GPL-linking headaches while preserving 100% of our MDEC-aware Rust restoration pipeline.
- **License**: Dual-licensed **`MIT OR Apache-2.0`** (standard Rust ecosystem dual license).
- **Initial scope**: Video & audio extraction/conversion from BIN/CUE disc images, focused first on our 3 target sample games before broadening compatibility.

---

## 2. Clean-Room Specification Policy

`jPSXdec`'s source code is distributed under a non-commercial source-available license (`jpsxdec/doc/LICENSE.txt`), which is incompatible with `MIT OR Apache-2.0`.

To ensure clean provenance:
- Implement all decoders, demuxers, readers, and encoders **strictly from public specifications**:
  - **ECMA-119 / ISO 9660** (disc filesystem)
  - **CD-ROM Yellow Book & CD-ROM XA Green Book** (sector layouts, subheaders, XA ADPCM)
  - **Nocash PSX Hardware Specifications** (MDEC, SPU ADPCM, CD-ROM registers & timings)
  - **MPEG-1 (ISO/IEC 11172-2)** (IDCT, zigzag, VLC tables)
  - **ITU-R BT.601 / BT.709** (color matrices, transfer characteristics, range & siting)
  - **Matroska / EBML** specification (uncompressed VFR A/V pipe into FFmpeg)
  - **`PlayStation1_STR_format.txt`** (permissively MIT-licensed format documentation)
- **Never** copy, port, or translate `jPSXdec`'s Java implementation.
- Use `jPSXdec` solely as a **black-box CLI oracle** (comparing output frame counts, durations, audio alignment, and objective/visual quality metrics) on local test discs.

---

## 3. Initial Scope & Target Validation Discs

Local real-world validation discs are stored outside git at `C:\Users\mhunt\ps1-samples\` (never commit game assets to the repository):

| Game | File | Sectors (2352 B) | Detected Format Notes |
|---|---|---|---|
| **Koudelka (Japan) (Disc 4)** | `koudelka/disc-4.bin` + `.cue` | 267,184 | Mode 2/2352; standard STR v2 (`0x80010160`, 320×240, 9 video chunks/frame + 1 XA sector = 15 fps); XA ADPCM (`coding=0x01`, 37.8 kHz stereo 4-bit); also contains 34,331 `0x00010160` and 167 `0x00000160` Form 1 sectors to inspect during Phase 1. |
| **Parasite Eve (Japan) (Disc 1)** | `parasite-eve/disc-1.bin` + `.cue` | 210,677 | Mode 2/2352; standard STR v2 (`0x80010160`, 320×240, 9 video chunks/frame + 1 XA sector = 15 fps); XA ADPCM (`coding=0x01`, 37.8 kHz stereo 4-bit). |
| **Parasite Eve II (Japan, Asia) (Disc 1)** | `parasite-eve-ii/disc-1.bin` + `.cue` | 251,060 | Mode 2/2352; standard STR v3 (`0x80010160`, 320×240, 9 video chunks/frame + 1 XA sector = 15 fps); XA ADPCM (`coding=0x01`, 37.8 kHz stereo 4-bit). |

Together these three discs exercise both **STR v2** and **STR v3** bitstreams plus **XA ADPCM** right out of the box.

### Real-World CUE Filename Edge Case
All three `.cue` files reference the original Redump `.bin` filename (e.g., `FILE "Koudelka (Japan) (Disc 4).bin" BINARY`), while the files on disk were renamed (`disc-4.bin`, `disc-1.bin`). The CUE loader in `psx-disc` must handle this gracefully:
1. Resolve the path listed in the `.cue` `FILE` directive relative to the `.cue` directory.
2. If missing and the `.cue` has a single `FILE` entry, fall back to `<cue_stem>.bin` (case-insensitive) and emit a clear warning.
3. If still missing and there is exactly one `.bin` file in the same directory, fall back to it with a clear warning.
4. Otherwise return a structured error listing what was expected.

### Synthetic Unit-Test Fixtures
Unit and integration tests in `cargo test` will generate **synthetic clean-room BIN/CUE fixtures** in Rust (known DCT blocks, known per-block `qscale` values, known sine-wave XA ADPCM sectors) so CI and local tests always pass without copyrighted game data.

---

## 4. Workspace Architecture

```text
ps1-video-converter/
├── Cargo.toml
├── LICENSE-MIT
├── LICENSE-APACHE
├── docs/
│   └── PLAN.md
├── crates/
│   ├── psx-disc/        # CUE/BIN reader (with filename fallback), raw sector parser, ISO 9660, mmap
│   ├── psx-index/       # Sliding-window sector claimer, stream assembler, exact sector VFR PTS
│   ├── psx-mdec/        # Clean-room STR v1/v2/v3 bitstream decoder, DCT+qscale, IDCTs, MDEC→JPEG
│   ├── psx-adpcm/       # XA ADPCM (4/8-bit, mono/stereo) & SPU ADPCM in f32, limiting, resampling
│   ├── psx-enhance/     # QP-guided deblocking/deringing, luma-guided chroma, 10-bit & colorimetry
│   ├── psx-export/      # MediaSink trait: native PNG/WAV/FLAC + pure-Rust EBML→FFmpeg VFR pipe
│   └── psx-cli/         # clap CLI (index, info, extract, convert, batch) with JSON output
└── apps/
    └── gui/             # Tauri v2 desktop app + React + TypeScript frontend
```

### Crate Responsibilities

- **`crates/psx-disc`**:
  - `.cue` parser supporting multi-file/multi-track layouts and renamed `.bin` fallback with warnings.
  - Raw sector reader supporting 2048, 2336, 2352, and 2448-byte sectors via memory-mapped I/O (`memmap2`).
  - Mode 2 Form 1 / Form 2 subheader parsing (`file`, `channel`, `submode`, `codinginfo`).
  - ISO 9660 filesystem reader for correlating streams with disc file paths.
- **`crates/psx-index`**:
  - Clean sliding-window sector claimer and lookahead buffer (avoiding recursive claim chains).
  - Demuxes interleaved STR video frames and XA audio streams grouped by `(file, channel)` and contiguous sector ranges.
  - Computes **exact rational sector-based presentation timestamps (PTS)**: `sector / 150` s (2x) or `sector / 75` s (1x). Eliminates AVI CFR guessing and A/V sync drift by design.
  - Tracks optional disc-wide sector classification map for the GUI visualizer.
- **`crates/psx-mdec`**:
  - Clean-room bitstream uncompressors for STR v1/v2 and STR v3.
  - Retains decoded DCT coefficients **and per-block `qscale` + quantization matrix** for downstream MDEC-aware restoration.
  - Selectable IDCT implementations:
    - **Analytical IEEE IDCT** (`f64`, eliminates truncated hardware cosine table bias).
    - **Hardware-Accurate PS1 MDEC IDCT** (faithful fixed-point cosine table for purists).
  - Optional lossless MDEC-to-JPEG direct translator for archival `.jpg` / MJPEG workflows.
- **`crates/psx-adpcm`**:
  - XA ADPCM decoder (4-bit and 8-bit, mono and stereo, 37.8 kHz and 18.9 kHz) outputting `f32` PCM with headroom to avoid filter-overshoot clipping.
  - SPU ADPCM decoder (prepared for Phase 4 / game-specific formats).
  - Soft-limiting / proper rounding on integer output, optional damaged-sector click concealment, and high-quality polyphase sinc resampling (`rubato`) to 48 kHz for Opus/AAC exports.
- **`crates/psx-enhance`**:
  - Keeps decoded planes in `f32`/`f64` straight into **10-bit YCbCr** (`yuv420p10le` / `yuv444p10le`) or **dithered 8-bit** output to prevent dark-gradient banding.
  - **QP-guided POCS / overcomplete-DCT deblocking & deringing**: uses each block's exact `qscale` bounds to suppress 8×8 blocking and mosquito ringing while staying faithful to the quantized bitstream.
  - **Luma-guided chroma upsampling** (joint bilateral / edge-directed) paired with accurate centered MPEG-1/JPEG chroma siting to reduce color bleeding.
  - Explicit **BT.601 / BT.709 colorimetry**, range metadata, and **SAR/DAR** flagging (preserving native pixel dimensions while signaling 4:3 CRT display aspect ratio).
  - Optional light motion-compensated temporal denoising (MCTF) and motion-adaptive deinterlacing (via FFmpeg `bwdif` when needed).
- **`crates/psx-export`**:
  - `MediaSink` trait decoupling decoding from output encoding.
  - Pure-Rust sinks for PNG sequences (8/16-bit), WAV, and FLAC.
  - Managed **FFmpeg subprocess** (located via Tauri sidecar or `PATH`, validated at startup) fed by a lightweight pure-Rust **EBML/Matroska stdin muxer** carrying uncompressed 10-bit planar YCbCr video + `f32`/`s24` PCM audio with exact rational VFR PTS timestamps in a single stream (zero temp files, zero CFR drift).
- **`crates/psx-cli`**:
  - `clap`-based CLI supporting `index`, `info`, `extract`, `convert`, and `batch`.
  - Structured `--json` output mode for automation and black-box verification.
- **`apps/gui`**:
  - **Tauri v2** desktop application with **React + TypeScript**.
  - Virtualized disc item tree-table with search/filter.
  - Interactive Canvas/WebGL **disc sector map** (replacing jPSXdec's huge PDF export).
  - Real-time FMV preview player with **split-screen raw vs. enhanced filter comparison**.
  - Batch export queue with user-friendly presets and live progress/log reporting.

---

## 5. Output Formats & Presets

| Preset / Use Case | Container | Video Codec | Audio Codec | Notes |
|---|---|---|---|---|
| **Modern Shareable** (default) | `.mp4` / `.mkv` | H.264 (CRF, 8-bit or 10-bit) | AAC or Opus | Plays in browsers, phones, Discord, TVs |
| **High Efficiency** | `.mkv` / `.mp4` | AV1 (SVT-AV1) or HEVC (10-bit) | Opus | Best quality-to-size ratio, native VFR & 10-bit |
| **Archival Lossless** | `.mkv` | FFV1 (10-bit 4:4:4 or 4:2:0) | FLAC | Lossless archival standard, native VFR |
| **NLE Editing** | `.mov` / `.mkv` | ProRes 422 HQ / UtVideo | PCM / FLAC | Optional CFR snap for Resolve/Premiere |
| **Image Sequences** | Folder | PNG (8/16-bit), WebP, JPEG XL | — | Plus raw `.bs`/`.mdec` & lossless MDEC→JPEG |
| **Standalone Audio** | `.flac`, `.wav`, `.opus` | — | FLAC / PCM / Opus | Exact native rate (FLAC/WAV) or 48 kHz sinc-resampled (Opus) |

---

## 6. Phased Roadmap

### Phase 1 — Core Pipeline & CLI MVP
1. Scaffold Cargo workspace (`Cargo.toml`, `LICENSE-MIT`, `LICENSE-APACHE`, crate skeletons).
2. Implement `psx-disc` (CUE/BIN loader with renamed-file fallback, Mode 2 sector parser, ISO 9660 reader, `memmap2`).
3. Implement `psx-index` (sliding-window claimer, STR + XA stream assembler, exact rational VFR PTS; also inspect Koudelka's `0x00010160` / `0x00000160` Form 1 sectors).
4. Implement `psx-mdec` (clean-room STR v2 & v3 decoders, DCT + `qscale` representation, Analytical IEEE & HW-accurate PS1 IDCTs).
5. Implement `psx-adpcm` (clean-room XA ADPCM 4-bit/8-bit mono/stereo decoder in `f32`).
6. Implement `psx-export` (native PNG/WAV writers + pure-Rust uncompressed EBML/Matroska stdin pipe to FFmpeg).
7. Implement `psx-cli` (`index`, `info`, `extract`, `convert`, `batch`).
8. Validate end-to-end on **Koudelka (Disc 4)**, **Parasite Eve (Disc 1)**, and **Parasite Eve II (Disc 1)**; verify A/V sync, frame counts, and playback with `ffprobe` / `ffmpeg`.

### Phase 2 — Quality & MDEC-Aware Restoration Engine
1. Implement full `f32` → 10-bit YCbCr (`yuv420p10le` / `yuv444p10le`) and dithered 8-bit output pipeline.
2. Add explicit BT.601/BT.709 colorimetry, range flags, and SAR/DAR aspect-ratio metadata.
3. Implement QP-guided POCS / overcomplete-DCT deblocking & deringing (`psx-enhance`).
4. Implement luma-guided chroma upsampling (joint bilateral / edge-directed).
5. Add high-quality polyphase sinc audio resampling (`rubato`), soft-limiting, and optional damaged-sector concealment.
6. Build a comparison/benchmark harness (PSNR/SSIM + black-box oracle diff against `jPSXdec` outputs on the 3 sample discs).

### Phase 3 — Tauri v2 Desktop GUI (React + TypeScript)
1. Scaffold `apps/gui` with Tauri v2 + React + TypeScript + Vite.
2. Expose Rust indexing, preview frame decoding, and export job control via Tauri commands & events.
3. Build virtualized disc item browser, interactive Canvas/WebGL sector map, real-time A/V preview with split-screen raw vs. enhanced comparison, and batch export queue with presets.
4. Package FFmpeg sidecar discovery/bundling and verify clean Windows build.

### Phase 4 — Extended Compatibility
1. Add CHD (`chd-rs`) and multi-track Redump CD-DA track support.
2. Add SPU ADPCM and game-specific packet/sector formats (e.g., FF8, FF9, Chrono Cross, IKI, Serial Experiments Lain) via a clean plugin trait.
3. Optional TIM image extraction and STR v1 / lossless MDEC-to-JPEG refinements.
