use psx_enhance::ColorSpaceOut;
use std::io::{self, Write};

const UNKNOWN_SIZE: [u8; 8] = [0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];
const MAX_CLUSTER_SPAN_US: u64 = 30_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EbmlVideoPixelFormat {
    I420,
    Yuv420p10le,
    Yuv444p10le,
}

impl EbmlVideoPixelFormat {
    pub fn fourcc(self) -> [u8; 4] {
        match self {
            EbmlVideoPixelFormat::I420 => *b"I420",
            EbmlVideoPixelFormat::Yuv420p10le => [b'Y', b'3', 0x0B, 0x0A],
            EbmlVideoPixelFormat::Yuv444p10le => [b'Y', b'3', 0x00, 0x0A],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EbmlColorInfo {
    pub matrix_coeffs: u64,
    pub range: u64,
    pub transfer: u64,
    pub primaries: u64,
}

impl EbmlColorInfo {
    pub fn from_colorspace(cs: ColorSpaceOut) -> Self {
        match cs {
            ColorSpaceOut::Bt601Full => Self {
                matrix_coeffs: 5, // BT.470BG
                range: 2,         // Full
                transfer: 6,      // SMPTE 170M
                primaries: 6,     // SMPTE 170M
            },
            ColorSpaceOut::Bt601Limited => Self {
                matrix_coeffs: 5, // BT.470BG
                range: 1,         // Limited/Broadcast
                transfer: 6,      // SMPTE 170M
                primaries: 6,     // SMPTE 170M
            },
            ColorSpaceOut::Bt709Limited => Self {
                matrix_coeffs: 1, // BT.709
                range: 1,         // Limited/Broadcast
                transfer: 1,      // BT.709
                primaries: 1,     // BT.709
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct EbmlVideoFormat {
    pub width: u32,
    pub height: u32,
    pub pixel_format: EbmlVideoPixelFormat,
    pub color: EbmlColorInfo,
}

#[derive(Debug, Clone, Copy)]
pub struct EbmlAudioFormat {
    pub sample_rate: u32,
    pub channels: u16,
}

/// Pure-Rust streaming Matroska/EBML muxer carrying uncompressed planar YCbCr video
/// (including 10-bit 4:4:4 `Y3[0][10]` and 4:2:0 `Y3[11][10]`) and IEEE f32 PCM audio
/// with 1-microsecond VFR timestamps.
pub struct EbmlMuxer<W: Write> {
    writer: W,
    cluster_start_us: Option<u64>,
}

impl<W: Write> EbmlMuxer<W> {
    pub fn new(
        mut writer: W,
        video: EbmlVideoFormat,
        audio: Option<EbmlAudioFormat>,
    ) -> io::Result<Self> {
        write_ebml_header(&mut writer)?;

        writer.write_all(&[0x18, 0x53, 0x80, 0x67])?;
        writer.write_all(&UNKNOWN_SIZE)?;

        let mut info = Vec::new();
        write_uint_elem(&mut info, &[0x2A, 0xD7, 0xB1], 1_000)?; // TimestampScale = 1 us
        write_str_elem(&mut info, &[0x4D, 0x80], "ps1-video-converter")?;
        write_str_elem(&mut info, &[0x57, 0x41], "ps1-video-converter")?;
        write_master(&mut writer, &[0x15, 0x49, 0xA9, 0x66], &info)?;

        let mut tracks = Vec::new();

        // Track 1: Video
        let mut v_colour = Vec::new();
        write_uint_elem(&mut v_colour, &[0x55, 0xB1], video.color.matrix_coeffs)?;
        write_uint_elem(&mut v_colour, &[0x55, 0xB7], 2)?; // ChromaSitingHorz: half/centered
        write_uint_elem(&mut v_colour, &[0x55, 0xB8], 2)?; // ChromaSitingVert: half/centered
        write_uint_elem(&mut v_colour, &[0x55, 0xB9], video.color.range)?;
        write_uint_elem(&mut v_colour, &[0x55, 0xBA], video.color.transfer)?;
        write_uint_elem(&mut v_colour, &[0x55, 0xBB], video.color.primaries)?;

        let mut v_info = Vec::new();
        write_uint_elem(&mut v_info, &[0xB0], video.width as u64)?;
        write_uint_elem(&mut v_info, &[0xBA], video.height as u64)?;
        write_master(&mut v_info, &[0x55, 0xB0], &v_colour)?;
        write_bytes_elem(&mut v_info, &[0x2E, 0xB5, 0x24], &video.pixel_format.fourcc())?;

        let mut v_track = Vec::new();
        write_uint_elem(&mut v_track, &[0xD7], 1)?;
        write_uint_elem(&mut v_track, &[0x73, 0xC5], 1)?;
        write_uint_elem(&mut v_track, &[0x83], 1)?; // video
        write_uint_elem(&mut v_track, &[0x9C], 0)?; // FlagLacing = 0
        write_str_elem(&mut v_track, &[0x86], "V_UNCOMPRESSED")?;
        write_master(&mut v_track, &[0xE0], &v_info)?;
        write_master(&mut tracks, &[0xAE], &v_track)?;

        // Track 2: Audio (optional)
        if let Some(aud) = audio {
            let mut a_info = Vec::new();
            write_f64_elem(&mut a_info, &[0xB5], aud.sample_rate as f64)?;
            write_uint_elem(&mut a_info, &[0x9F], aud.channels as u64)?;
            write_uint_elem(&mut a_info, &[0x62, 0x64], 32)?;

            let mut a_track = Vec::new();
            write_uint_elem(&mut a_track, &[0xD7], 2)?;
            write_uint_elem(&mut a_track, &[0x73, 0xC5], 2)?;
            write_uint_elem(&mut a_track, &[0x83], 2)?; // audio
            write_uint_elem(&mut a_track, &[0x9C], 0)?; // FlagLacing = 0
            write_str_elem(&mut a_track, &[0x86], "A_PCM/FLOAT/IEEE")?;
            write_master(&mut a_track, &[0xE1], &a_info)?;
            write_master(&mut tracks, &[0xAE], &a_track)?;
        }

        write_master(&mut writer, &[0x16, 0x54, 0xAE, 0x6B], &tracks)?;

        Ok(Self {
            writer,
            cluster_start_us: None,
        })
    }

    pub fn write_video_frame(&mut self, pts_us: u64, data: &[u8]) -> io::Result<()> {
        self.write_simple_block(1, pts_us, 0x80, data)
    }

    pub fn write_audio_packet(&mut self, pts_us: u64, pcm_f32_le_bytes: &[u8]) -> io::Result<()> {
        self.write_simple_block(2, pts_us, 0x80, pcm_f32_le_bytes)
    }

    pub fn finish(mut self) -> io::Result<W> {
        self.writer.flush()?;
        Ok(self.writer)
    }

    fn ensure_cluster(&mut self, pts_us: u64) -> io::Result<i16> {
        let need_new = match self.cluster_start_us {
            None => true,
            Some(start) => pts_us < start || pts_us - start >= MAX_CLUSTER_SPAN_US,
        };
        if need_new {
            self.writer.write_all(&[0x1F, 0x43, 0xB6, 0x75])?;
            self.writer.write_all(&UNKNOWN_SIZE)?;
            write_uint_elem(&mut self.writer, &[0xE7], pts_us)?;
            self.cluster_start_us = Some(pts_us);
        }
        let start = self.cluster_start_us.unwrap();
        let rel = pts_us as i64 - start as i64;
        Ok(rel.clamp(i16::MIN as i64, i16::MAX as i64) as i16)
    }

    fn write_simple_block(
        &mut self,
        track_num: u8,
        pts_us: u64,
        flags: u8,
        payload: &[u8],
    ) -> io::Result<()> {
        let rel_ts = self.ensure_cluster(pts_us)?;
        let block_size = 1 + 2 + 1 + payload.len() as u64;
        self.writer.write_all(&[0xA3])?;
        write_vint_size(&mut self.writer, block_size)?;
        self.writer.write_all(&[0x80 | track_num])?;
        self.writer.write_all(&rel_ts.to_be_bytes())?;
        self.writer.write_all(&[flags])?;
        self.writer.write_all(payload)?;
        Ok(())
    }
}

fn write_ebml_header<W: Write>(w: &mut W) -> io::Result<()> {
    let mut hdr = Vec::new();
    write_uint_elem(&mut hdr, &[0x42, 0x86], 1)?;
    write_uint_elem(&mut hdr, &[0x42, 0xF7], 1)?;
    write_uint_elem(&mut hdr, &[0x42, 0xF2], 4)?;
    write_uint_elem(&mut hdr, &[0x42, 0xF3], 8)?;
    write_str_elem(&mut hdr, &[0x42, 0x82], "matroska")?;
    write_uint_elem(&mut hdr, &[0x42, 0x87], 4)?;
    write_uint_elem(&mut hdr, &[0x42, 0x85], 2)?;
    write_master(w, &[0x1A, 0x45, 0xDF, 0xA3], &hdr)
}

fn write_master<W: Write>(w: &mut W, id: &[u8], body: &[u8]) -> io::Result<()> {
    w.write_all(id)?;
    write_vint_size(w, body.len() as u64)?;
    w.write_all(body)
}

fn write_bytes_elem<W: Write>(w: &mut W, id: &[u8], bytes: &[u8]) -> io::Result<()> {
    w.write_all(id)?;
    write_vint_size(w, bytes.len() as u64)?;
    w.write_all(bytes)
}

fn write_str_elem<W: Write>(w: &mut W, id: &[u8], s: &str) -> io::Result<()> {
    write_bytes_elem(w, id, s.as_bytes())
}

fn write_uint_elem<W: Write>(w: &mut W, id: &[u8], val: u64) -> io::Result<()> {
    let be = val.to_be_bytes();
    let first_nz = be.iter().position(|&b| b != 0).unwrap_or(7);
    write_bytes_elem(w, id, &be[first_nz..])
}

fn write_f64_elem<W: Write>(w: &mut W, id: &[u8], val: f64) -> io::Result<()> {
    write_bytes_elem(w, id, &val.to_be_bytes())
}

fn write_vint_size<W: Write>(w: &mut W, val: u64) -> io::Result<()> {
    let len = if val < (1 << 7) - 1 {
        1
    } else if val < (1 << 14) - 1 {
        2
    } else if val < (1 << 21) - 1 {
        3
    } else if val < (1 << 28) - 1 {
        4
    } else if val < (1 << 35) - 1 {
        5
    } else if val < (1 << 42) - 1 {
        6
    } else if val < (1 << 49) - 1 {
        7
    } else {
        8
    };
    let mut buf = [0u8; 8];
    let mut v = val;
    for i in (0..len).rev() {
        buf[i] = (v & 0xFF) as u8;
        v >>= 8;
    }
    buf[0] |= 1 << (8 - len);
    w.write_all(&buf[..len])
}
