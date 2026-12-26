# ps1-video-converter

A modern, clean-room PlayStation 1 audio/video extractor and converter written in Rust (with a planned Tauri v2 + React/TypeScript GUI).

See [docs/PLAN.md](docs/PLAN.md) for the full architecture, clean-room specification policy, quality roadmap, and phases.

## Workspace Crates

- `crates/psx-disc` — CUE/BIN reader (with renamed-BIN fallback), raw sector parser, ISO 9660 reader, memory-mapped I/O.
- `crates/psx-mdec` — Clean-room STR v1/v2/v3 bitstream decoder, DCT + per-block `qscale` retention, Analytical IEEE & Hardware-Accurate PS1 MDEC IDCTs, YCbCr/RGB conversion.
- `crates/psx-adpcm` — Clean-room CD-ROM XA ADPCM decoder (4/8-bit, mono/stereo, 37.8/18.9 kHz) outputting `f32` PCM with recursive state clamping.
- `crates/psx-enhance` — MDEC-aware restoration & color pipeline: shifted/overcomplete 2D DCT non-negative garrote deblocking + POCS quantization-interval projection, luma-guided (joint bilateral) chroma upsampling, 10-bit YCbCr & BT.601/BT.709 colorimetry, Bayer/error-diffusion dithering, soft-limiting, TPDF audio dithering, and `rubato` polyphase sinc resampling.
- `crates/psx-index` — Single-pass STR video + XA audio stream indexer with ISO 9660 correlation and exact sector-based VFR timestamps.
- `crates/psx-export` — Native WAV/PNG (8- & 16-bit) sinks plus pure-Rust streaming EBML/Matroska muxer (`yuv444p10le` / `yuv420p10le` + `A_PCM/FLOAT/IEEE` with 1 µs VFR ticks) piped into FFmpeg (`shareable` H.264 MP4, `mkv-h264` 10-bit 4:4:4 MKV, `lossless` FFV1 10-bit 4:4:4 + FLAC MKV, `av1` 10-bit + Opus MKV, `prores` MOV).
- `crates/psx-cli` — Command-line interface (`index`, `convert`, `extract-audio`, `convert-all`, `compare`).

## Quick Start

Requires Rust (`cargo`), MSVC Build Tools (on Windows), and `ffmpeg`/`ffprobe` on `PATH` for video container encoding.

```sh
cargo test --workspace
cargo build --release --bin psx-cli

# List streams on a disc image
target/release/psx-cli index path/to/disc.cue

# Convert one stream (default: --enhance restored, 10-bit pipeline, 48 kHz resampled AAC)
target/release/psx-cli convert path/to/disc.cue --video 0 --preset shareable -o out.mp4

# Archival lossless (FFV1 10-bit 4:4:4 + native-rate FLAC)
target/release/psx-cli convert path/to/disc.cue --video 0 --preset lossless -o out.mkv

# Side-by-side raw vs restored visual comparison + metrics (blockiness, PSNR, POCS deviation)
target/release/psx-cli compare path/to/disc.cue --video 0 --frame 40 -o cmp_out

# Extract standalone XA audio (with optional 48 kHz sinc resampling & TPDF dither)
target/release/psx-cli extract-audio path/to/disc.cue --audio 0 --resample 48000 --dither -o audio.wav
```

### Enhancement Flags (`convert` / `convert-all`)
- `--enhance off|fidelity|restored|strong` (default: `restored`)
- `--idct analytical|hardware`
- `--deblock off|subtle|standard|strong`
- `--chroma nearest|bilinear|bicubic|luma-guided`
- `--dither none|bayer|error-diffusion`
- `--aspect square|ntsc-crt|pal-crt|4:3`
- `--preset shareable|mkv-h264|lossless|av1|prores|png-seq|png16-seq`

## Desktop GUI (Tauri v2 + React/TypeScript)

Located in `apps/gui`, featuring:
- Disc browser with stream search and drag-and-drop `.cue`/`.bin` loading
- Interactive Canvas **disc sector map** (color-coded Video / Audio / ISO with hover tooltips and click-to-select)
- Real-time preview player with **split-screen wipe** comparing Raw PS1 vs Restored output, plus live blockiness/PSNR/POCS metrics and paired XA audio preview
- Live restoration controls (IDCT, QP-guided deblocking, luma-guided chroma, dithering, aspect ratio) and background export queue with progress bars

```sh
# Frontend build check
cd apps/gui
npm install
npm run build

# Run Tauri GUI (with Rust + MSVC Build Tools on PATH)
npx @tauri-apps/cli dev
# or build standalone desktop executable
npx @tauri-apps/cli build
```

## License

Dual-licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option.
