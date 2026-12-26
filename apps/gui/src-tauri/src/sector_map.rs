use psx_index::DiscIndex;
use serde::Serialize;

pub const MAP_KIND_EMPTY: u8 = 0;
pub const MAP_KIND_ISO: u8 = 1;
pub const MAP_KIND_AUDIO: u8 = 2;
pub const MAP_KIND_VIDEO: u8 = 3;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SectorMapBin {
    pub start_lba: u32,
    pub end_lba: u32,
    pub kind: u8,
    pub stream_id: Option<usize>,
}

/// Downsamples the entire disc sector space into at most `target_bins` bins
/// using priority: Video (3) > Audio (2) > ISO data (1) > Empty (0).
pub fn build_sector_map(index: &DiscIndex, target_bins: usize) -> Vec<SectorMapBin> {
    let total = index.sector_count;
    if total == 0 || target_bins == 0 {
        return Vec::new();
    }
    let bin_count = (total as usize).min(target_bins);
    let mut bins: Vec<SectorMapBin> = (0..bin_count)
        .map(|i| {
            let start = ((i as u64 * total as u64) / bin_count as u64) as u32;
            let end = (((i as u64 + 1) * total as u64) / bin_count as u64)
                .saturating_sub(1)
                .max(start as u64) as u32;
            SectorMapBin {
                start_lba: start,
                end_lba: end,
                kind: MAP_KIND_EMPTY,
                stream_id: None,
            }
        })
        .collect();

    let mut mark_range = |start_lba: u32, end_lba: u32, kind: u8, stream_id: Option<usize>| {
        if total == 0 {
            return;
        }
        let s = start_lba.min(total - 1) as u64;
        let e = end_lba.min(total - 1).max(start_lba.min(total - 1)) as u64;
        let b0 = ((s * bin_count as u64) / total as u64) as usize;
        let b1 = (((e * bin_count as u64) / total as u64) as usize).min(bin_count - 1);
        for bin in &mut bins[b0..=b1] {
            if kind > bin.kind {
                bin.kind = kind;
                bin.stream_id = stream_id;
            }
        }
    };

    for f in &index.iso_files {
        if f.sector_count > 0 {
            mark_range(f.start_sector, f.end_sector_exclusive().saturating_sub(1), MAP_KIND_ISO, None);
        }
    }
    for a in &index.audio_streams {
        mark_range(a.start_sector, a.end_sector, MAP_KIND_AUDIO, Some(a.id));
    }
    for v in &index.video_streams {
        mark_range(v.start_sector, v.end_sector, MAP_KIND_VIDEO, Some(v.id));
    }

    bins
}

#[cfg(test)]
mod tests {
    use super::*;
    use psx_adpcm::XaCoding;
    use psx_disc::IsoFile;
    use psx_index::{VideoStream, XaAudioStream};

    #[test]
    fn sector_map_respects_video_over_audio_over_iso_priority() {
        let index = DiscIndex {
            source_path: "test.bin".into(),
            sector_count: 1000,
            warnings: Vec::new(),
            iso_files: vec![IsoFile {
                path: "/MOVIE.STR".into(),
                start_sector: 100,
                size_bytes: 500 * 2048,
                sector_count: 500,
            }],
            video_streams: vec![VideoStream {
                id: 7,
                iso_path: Some("/MOVIE.STR".into()),
                xa_file: 1,
                xa_channel: 1,
                width: 320,
                height: 240,
                version: 2,
                start_sector: 200,
                end_sector: 400,
                frame_count: 20,
                duration_sec_2x: 1.33,
                associated_audio_ids: vec![3],
                frames: Vec::new(),
            }],
            audio_streams: vec![XaAudioStream {
                id: 3,
                iso_path: Some("/MOVIE.STR".into()),
                xa_file: 1,
                xa_channel: 1,
                coding: XaCoding::from_byte(0x01).unwrap(),
                start_sector: 200,
                end_sector: 500,
                sector_count: 30,
                duration_sec_2x: 2.0,
                associated_video_id: Some(7),
                sectors: Vec::new(),
            }],
        };

        let bins = build_sector_map(&index, 100);
        assert_eq!(bins.len(), 100);
        assert_eq!(bins[5].kind, MAP_KIND_EMPTY);
        assert_eq!(bins[12].kind, MAP_KIND_ISO);
        assert_eq!(bins[25].kind, MAP_KIND_VIDEO);
        assert_eq!(bins[25].stream_id, Some(7));
        assert_eq!(bins[45].kind, MAP_KIND_AUDIO);
        assert_eq!(bins[45].stream_id, Some(3));
    }
}
