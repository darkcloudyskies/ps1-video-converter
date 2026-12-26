use crate::str_sector::{STR_CHUNK_DATA_OFFSET, STR_CHUNK_DATA_SIZE, StrVideoSectorHeader};
use psx_adpcm::XaCoding;
use psx_disc::{DiscImage, IsoFile, parse_iso9660};
use serde::Serialize;
use std::collections::HashMap;

const MAX_VIDEO_SECTOR_GAP: u32 = 64;
const MAX_AUDIO_SECTOR_GAP: u32 = 64;
const PAIR_MARGIN_SECTORS: u32 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiscSpeed {
    Single1x = 75,
    #[default]
    Double2x = 150,
}

impl DiscSpeed {
    pub fn sectors_per_sec(self) -> u64 {
        self as u64
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct VideoFrameRef {
    pub frame_number: u32,
    pub width: u16,
    pub height: u16,
    pub version: u16,
    pub demux_size: u32,
    pub chunk_count: u16,
    pub start_sector: u32,
    pub end_sector: u32,
    pub chunk_sectors: Vec<u32>,
    pub complete: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct VideoStream {
    pub id: usize,
    pub iso_path: Option<String>,
    pub xa_file: u8,
    pub xa_channel: u8,
    pub width: u16,
    pub height: u16,
    pub version: u16,
    pub start_sector: u32,
    pub end_sector: u32,
    pub frame_count: usize,
    pub duration_sec_2x: f64,
    pub associated_audio_ids: Vec<usize>,
    #[serde(skip_serializing)]
    pub frames: Vec<VideoFrameRef>,
}

#[derive(Debug, Clone, Serialize)]
pub struct XaAudioStream {
    pub id: usize,
    pub iso_path: Option<String>,
    pub xa_file: u8,
    pub xa_channel: u8,
    pub coding: XaCoding,
    pub start_sector: u32,
    pub end_sector: u32,
    pub sector_count: usize,
    pub duration_sec_2x: f64,
    pub associated_video_id: Option<usize>,
    #[serde(skip_serializing)]
    pub sectors: Vec<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiscIndex {
    pub source_path: String,
    pub sector_count: u32,
    pub warnings: Vec<String>,
    pub iso_files: Vec<IsoFile>,
    pub video_streams: Vec<VideoStream>,
    pub audio_streams: Vec<XaAudioStream>,
}

struct PendingFrame {
    header: StrVideoSectorHeader,
    chunks: Vec<Option<u32>>,
    start_sector: u32,
    end_sector: u32,
}

impl PendingFrame {
    fn finalize(self) -> VideoFrameRef {
        let complete = self.chunks.iter().all(Option::is_some);
        let chunk_sectors: Vec<u32> = self.chunks.into_iter().flatten().collect();
        VideoFrameRef {
            frame_number: self.header.frame_number,
            width: self.header.width,
            height: self.header.height,
            version: self.header.version,
            demux_size: self.header.demux_size,
            chunk_count: self.header.chunk_count,
            start_sector: self.start_sector,
            end_sector: self.end_sector,
            chunk_sectors,
            complete,
        }
    }
}

pub fn index_disc(disc: &DiscImage) -> DiscIndex {
    let iso_files = parse_iso9660(disc);
    let mut iso_cursor = 0usize;

    let mut pending_frames: HashMap<(u8, u8), PendingFrame> = HashMap::new();
    let mut open_videos: HashMap<(u8, u8), VideoStream> = HashMap::new();
    let mut video_streams: Vec<VideoStream> = Vec::new();

    let mut open_audios: HashMap<(u8, u8), (XaAudioStream, bool)> = HashMap::new();
    let mut audio_streams: Vec<XaAudioStream> = Vec::new();

    let total = disc.sector_count();
    for lba in 0..total {
        let Some(sec) = disc.read_sector(lba) else {
            continue;
        };
        let Some(sub) = sec.subheader else {
            continue;
        };

        while iso_cursor < iso_files.len() && iso_files[iso_cursor].end_sector_exclusive() <= lba {
            iso_cursor += 1;
        }
        let iso_path = iso_files
            .get(iso_cursor)
            .filter(|f| f.contains_sector(lba))
            .map(|f| f.path.as_str());

        let key = (sub.file, sub.channel);

        if sub.is_audio() && sub.is_form2() {
            if let Some(coding) = XaCoding::from_byte(sub.coding_info) {
                let split = match open_audios.get(&key) {
                    Some((cur, prev_eof)) => {
                        cur.iso_path.as_deref() != iso_path
                            || cur.coding != coding
                            || lba.saturating_sub(cur.end_sector) > MAX_AUDIO_SECTOR_GAP
                            || (*prev_eof && lba.saturating_sub(cur.end_sector) > 16)
                    }
                    None => false,
                };
                if split && let Some((done, _)) = open_audios.remove(&key) {
                    audio_streams.push(finalize_audio(done));
                }
                let entry = open_audios.entry(key).or_insert_with(|| {
                    (
                        XaAudioStream {
                            id: 0,
                            iso_path: iso_path.map(str::to_string),
                            xa_file: sub.file,
                            xa_channel: sub.channel,
                            coding,
                            start_sector: lba,
                            end_sector: lba,
                            sector_count: 0,
                            duration_sec_2x: 0.0,
                            associated_video_id: None,
                            sectors: Vec::new(),
                        },
                        false,
                    )
                });
                entry.0.end_sector = lba;
                entry.0.sectors.push(lba);
                entry.1 = sub.is_eof();
            }
            continue;
        }

        if let Some(hdr) = StrVideoSectorHeader::parse(sec.user_data()) {
            let need_flush = match pending_frames.get(&key) {
                Some(p) => {
                    p.header.frame_number != hdr.frame_number
                        || p.header.chunk_count != hdr.chunk_count
                        || p.header.width != hdr.width
                        || p.header.height != hdr.height
                        || p.chunks[hdr.chunk_index as usize].is_some()
                }
                None => false,
            };
            if need_flush && let Some(done) = pending_frames.remove(&key) {
                let frame = done.finalize();
                push_frame(key, iso_path, frame, &mut open_videos, &mut video_streams);
            }
            let p = pending_frames.entry(key).or_insert_with(|| PendingFrame {
                header: hdr,
                chunks: vec![None; hdr.chunk_count as usize],
                start_sector: lba,
                end_sector: lba,
            });
            p.chunks[hdr.chunk_index as usize] = Some(lba);
            p.end_sector = lba;

            if hdr.chunk_index + 1 == hdr.chunk_count && p.chunks.iter().all(Option::is_some) {
                let done = pending_frames.remove(&key).unwrap();
                let frame = done.finalize();
                push_frame(key, iso_path, frame, &mut open_videos, &mut video_streams);
            }
        }
    }

    for (key, pending) in pending_frames {
        let iso_path = find_iso_path(&iso_files, pending.start_sector);
        push_frame(
            key,
            iso_path,
            pending.finalize(),
            &mut open_videos,
            &mut video_streams,
        );
    }
    for (_, vs) in open_videos {
        video_streams.push(finalize_video(vs));
    }
    for (_, (aus, _)) in open_audios {
        audio_streams.push(finalize_audio(aus));
    }

    video_streams.sort_by_key(|v| (v.start_sector, v.xa_file, v.xa_channel));
    for (i, v) in video_streams.iter_mut().enumerate() {
        v.id = i;
    }
    audio_streams.sort_by_key(|a| (a.start_sector, a.xa_file, a.xa_channel));
    for (i, a) in audio_streams.iter_mut().enumerate() {
        a.id = i;
    }

    // Pair overlapping XA audio streams with their video streams.
    for a in &mut audio_streams {
        let mut best: Option<(usize, u32)> = None;
        for v in &video_streams {
            if v.xa_file != a.xa_file {
                continue;
            }
            if v.iso_path.is_some() && a.iso_path.is_some() && v.iso_path != a.iso_path {
                continue;
            }
            let v_start = v.start_sector.saturating_sub(PAIR_MARGIN_SECTORS);
            let v_end = v.end_sector.saturating_add(PAIR_MARGIN_SECTORS);
            let overlap_start = a.start_sector.max(v_start);
            let overlap_end = a.end_sector.min(v_end);
            if overlap_start <= overlap_end {
                let overlap = overlap_end - overlap_start + 1;
                if best.is_none_or(|(_, b)| overlap > b) {
                    best = Some((v.id, overlap));
                }
            }
        }
        if let Some((vid, _)) = best {
            a.associated_video_id = Some(vid);
            video_streams[vid].associated_audio_ids.push(a.id);
        }
    }

    DiscIndex {
        source_path: disc.source_path().display().to_string(),
        sector_count: total,
        warnings: disc.warnings().to_vec(),
        iso_files,
        video_streams,
        audio_streams,
    }
}

fn push_frame(
    key: (u8, u8),
    iso_path: Option<&str>,
    frame: VideoFrameRef,
    open_videos: &mut HashMap<(u8, u8), VideoStream>,
    finished: &mut Vec<VideoStream>,
) {
    let split = match open_videos.get(&key) {
        Some(cur) => {
            let prev = cur.frames.last().unwrap();
            cur.iso_path.as_deref() != iso_path
                || cur.width != frame.width
                || cur.height != frame.height
                || frame.frame_number <= prev.frame_number
                || frame.start_sector.saturating_sub(prev.end_sector) > MAX_VIDEO_SECTOR_GAP
        }
        None => false,
    };
    if split && let Some(done) = open_videos.remove(&key) {
        finished.push(finalize_video(done));
    }
    let vs = open_videos.entry(key).or_insert_with(|| VideoStream {
        id: 0,
        iso_path: iso_path.map(str::to_string),
        xa_file: key.0,
        xa_channel: key.1,
        width: frame.width,
        height: frame.height,
        version: frame.version,
        start_sector: frame.start_sector,
        end_sector: frame.end_sector,
        frame_count: 0,
        duration_sec_2x: 0.0,
        associated_audio_ids: Vec::new(),
        frames: Vec::new(),
    });
    vs.end_sector = frame.end_sector;
    vs.frames.push(frame);
}

fn finalize_video(mut v: VideoStream) -> VideoStream {
    v.frame_count = v.frames.len();
    v.duration_sec_2x = (v.end_sector.saturating_sub(v.start_sector) + 1) as f64 / 150.0;
    v
}

fn finalize_audio(mut a: XaAudioStream) -> XaAudioStream {
    a.sector_count = a.sectors.len();
    a.duration_sec_2x = (a.end_sector.saturating_sub(a.start_sector) + 1) as f64 / 150.0;
    a
}

fn find_iso_path(iso_files: &[IsoFile], lba: u32) -> Option<&str> {
    iso_files
        .iter()
        .find(|f| f.contains_sector(lba))
        .map(|f| f.path.as_str())
}

pub fn frame_pts_us(frame: &VideoFrameRef, origin_sector: u32, speed: DiscSpeed) -> u64 {
    let delta = frame.end_sector.saturating_sub(origin_sector) as u64;
    let sps = speed.sectors_per_sec();
    (delta * 1_000_000 + sps / 2) / sps
}

pub fn audio_sector_pts_us(sector: u32, origin_sector: u32, speed: DiscSpeed) -> u64 {
    let delta = sector.saturating_sub(origin_sector) as u64;
    let sps = speed.sectors_per_sec();
    (delta * 1_000_000 + sps / 2) / sps
}

pub fn demux_frame_bytes(disc: &DiscImage, frame: &VideoFrameRef) -> Vec<u8> {
    let total_cap = frame.chunk_sectors.len() * STR_CHUNK_DATA_SIZE;
    let mut out = Vec::with_capacity(total_cap);
    for &lba in &frame.chunk_sectors {
        if let Some(sec) = disc.read_sector(lba) {
            let ud = sec.user_data();
            if ud.len() >= STR_CHUNK_DATA_OFFSET + STR_CHUNK_DATA_SIZE {
                out.extend_from_slice(
                    &ud[STR_CHUNK_DATA_OFFSET..STR_CHUNK_DATA_OFFSET + STR_CHUNK_DATA_SIZE],
                );
            }
        }
    }
    if frame.demux_size > 0 && (frame.demux_size as usize) < out.len() {
        out.truncate(frame.demux_size as usize);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use psx_disc::{SectorSize, sector::SYNC_PATTERN};

    fn make_str_sector(file: u8, ch: u8, frame_num: u32, chunk_idx: u16, chunk_cnt: u16) -> [u8; 2352] {
        let mut s = [0u8; 2352];
        s[0..12].copy_from_slice(&SYNC_PATTERN);
        s[15] = 2;
        s[16] = file;
        s[17] = ch;
        s[18] = 0x48;
        let ud = &mut s[24..2072];
        ud[0..4].copy_from_slice(&0x8001_0160u32.to_le_bytes());
        ud[4..6].copy_from_slice(&chunk_idx.to_le_bytes());
        ud[6..8].copy_from_slice(&chunk_cnt.to_le_bytes());
        ud[8..12].copy_from_slice(&frame_num.to_le_bytes());
        ud[12..16].copy_from_slice(&2016u32.to_le_bytes());
        ud[16..18].copy_from_slice(&320u16.to_le_bytes());
        ud[18..20].copy_from_slice(&240u16.to_le_bytes());
        ud[22..24].copy_from_slice(&0x3800u16.to_le_bytes());
        ud[24..26].copy_from_slice(&1u16.to_le_bytes());
        ud[26..28].copy_from_slice(&2u16.to_le_bytes());
        s
    }

    fn make_xa_sector(file: u8, ch: u8, coding: u8) -> [u8; 2352] {
        let mut s = [0u8; 2352];
        s[0..12].copy_from_slice(&SYNC_PATTERN);
        s[15] = 2;
        s[16] = file;
        s[17] = ch;
        s[18] = 0x64;
        s[19] = coding;
        s
    }

    #[test]
    fn splits_back_to_back_movies_and_pairs_audio() {
        let mut data = Vec::new();
        // Movie 1: frames 1..=2 with interleaved XA
        for f in 1..=2u32 {
            data.extend_from_slice(&make_str_sector(1, 1, f, 0, 2));
            data.extend_from_slice(&make_xa_sector(1, 1, 0x01));
            data.extend_from_slice(&make_str_sector(1, 1, f, 1, 2));
        }
        // Movie 2: resets frame_number to 1
        for f in 1..=2u32 {
            data.extend_from_slice(&make_str_sector(1, 1, f, 0, 2));
            data.extend_from_slice(&make_str_sector(1, 1, f, 1, 2));
        }
        let disc = DiscImage::in_memory(data, SectorSize::Raw2352);
        let idx = index_disc(&disc);
        assert_eq!(idx.video_streams.len(), 2);
        assert_eq!(idx.audio_streams.len(), 1);
        assert_eq!(idx.video_streams[0].associated_audio_ids, vec![0]);
        assert_eq!(idx.audio_streams[0].associated_video_id, Some(0));
    }
}
