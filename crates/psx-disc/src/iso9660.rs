use crate::disc::DiscImage;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IsoFile {
    pub path: String,
    pub start_sector: u32,
    pub size_bytes: u32,
    pub sector_count: u32,
}

impl IsoFile {
    pub fn end_sector_exclusive(&self) -> u32 {
        self.start_sector.saturating_add(self.sector_count)
    }

    pub fn contains_sector(&self, lba: u32) -> bool {
        lba >= self.start_sector && lba < self.end_sector_exclusive()
    }
}

pub fn parse_iso9660(disc: &DiscImage) -> Vec<IsoFile> {
    let Some(pvd_sector) = disc.read_sector(16) else {
        return Vec::new();
    };
    let pvd = pvd_sector.user_data();
    if pvd.len() < 190 || pvd[0] != 0x01 || &pvd[1..6] != b"CD001" {
        return Vec::new();
    }

    let root = &pvd[156..190];
    let root_lba = read_u32_le(&root[2..6]);
    let root_size = read_u32_le(&root[10..14]);

    let mut files = Vec::new();
    let mut visited = std::collections::HashSet::new();
    walk_dir(disc, "", root_lba, root_size, &mut visited, &mut files);
    files.sort_by_key(|f| (f.start_sector, f.path.clone()));
    files
}

fn walk_dir(
    disc: &DiscImage,
    prefix: &str,
    dir_lba: u32,
    dir_size: u32,
    visited: &mut std::collections::HashSet<u32>,
    out: &mut Vec<IsoFile>,
) {
    if !visited.insert(dir_lba) || dir_size == 0 || dir_size > 16 * 1024 * 1024 {
        return;
    }
    let sectors = dir_size.div_ceil(2048);
    let mut buf = Vec::with_capacity(sectors as usize * 2048);
    for i in 0..sectors {
        let Some(sec) = disc.read_sector(dir_lba.saturating_add(i)) else {
            break;
        };
        let ud = sec.user_data();
        buf.extend_from_slice(&ud[..ud.len().min(2048)]);
    }

    let limit = (dir_size as usize).min(buf.len());
    let mut pos = 0usize;
    while pos < limit {
        let rec_len = buf[pos] as usize;
        if rec_len == 0 {
            let next_sector = ((pos / 2048) + 1) * 2048;
            if next_sector >= limit {
                break;
            }
            pos = next_sector;
            continue;
        }
        if pos + rec_len > buf.len() || rec_len < 34 {
            break;
        }
        let rec = &buf[pos..pos + rec_len];
        let ext_lba = read_u32_le(&rec[2..6]);
        let ext_len = read_u32_le(&rec[10..14]);
        let flags = rec[25];
        let name_len = rec[32] as usize;
        if 33 + name_len <= rec.len() {
            let raw_name = &rec[33..33 + name_len];
            let is_special = name_len == 1 && (raw_name[0] == 0x00 || raw_name[0] == 0x01);
            if !is_special {
                let mut name = String::from_utf8_lossy(raw_name).into_owned();
                if let Some(stripped) = name.strip_suffix(";1") {
                    name = stripped.to_string();
                }
                let full_path = format!("{prefix}/{name}");
                let is_dir = (flags & 0x02) != 0;
                if is_dir {
                    walk_dir(disc, &full_path, ext_lba, ext_len, visited, out);
                } else {
                    out.push(IsoFile {
                        path: full_path,
                        start_sector: ext_lba,
                        size_bytes: ext_len,
                        sector_count: ext_len.div_ceil(2048),
                    });
                }
            }
        }
        pos += rec_len;
    }
}

pub fn find_file_for_sector<'a>(files: &'a [IsoFile], lba: u32) -> Option<&'a IsoFile> {
    files.iter().find(|f| f.contains_sector(lba))
}

fn read_u32_le(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cue::{parse_cue, resolve_cue_bin_path};
    use crate::sector::{SYNC_PATTERN, SectorSize, SectorView};

    #[test]
    fn parses_cue_and_falls_back_to_stem_bin() {
        let cue_text = "FILE \"Missing Original Name.bin\" BINARY\r\n  TRACK 01 MODE2/2352\r\n    INDEX 01 00:00:00\r\n";
        let cue = parse_cue(cue_text).unwrap();
        assert_eq!(cue.files.len(), 1);
        assert_eq!(cue.files[0].filename, "Missing Original Name.bin");
        assert_eq!(cue.files[0].tracks[0].index01_lba, 0);

        let dir = std::env::temp_dir().join("psx_disc_cue_fallback_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cue_path = dir.join("disc-1.cue");
        let bin_path = dir.join("disc-1.bin");
        std::fs::write(&cue_path, cue_text).unwrap();
        std::fs::write(&bin_path, []).unwrap();

        let mut warnings = Vec::new();
        let resolved = resolve_cue_bin_path(&cue_path, &cue.files[0].filename, true, &mut warnings).unwrap();
        assert_eq!(resolved, bin_path);
        assert_eq!(warnings.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_raw_2352_form1_and_form2() {
        let mut raw = vec![0u8; 2352];
        raw[0..12].copy_from_slice(&SYNC_PATTERN);
        raw[15] = 2;
        raw[16] = 1; // file
        raw[17] = 2; // channel
        raw[18] = 0x48; // realtime + data (form 1)
        raw[24] = 0xAA;
        let view1 = SectorView::from_raw(5, &raw, SectorSize::Raw2352);
        assert!(view1.has_valid_sync());
        assert_eq!(view1.user_data().len(), 2048);
        assert_eq!(view1.user_data()[0], 0xAA);
        assert!(view1.subheader.unwrap().is_realtime());

        raw[18] = 0x64; // realtime + form2 + audio
        let view2 = SectorView::from_raw(6, &raw, SectorSize::Raw2352);
        assert!(view2.is_mode2_form2());
        assert_eq!(view2.user_data().len(), 2324);
    }

    #[test]
    fn parses_synthetic_iso9660() {
        let mut img = vec![0u8; 20 * 2048];
        // PVD at sector 16
        let pvd = &mut img[16 * 2048..17 * 2048];
        pvd[0] = 0x01;
        pvd[1..6].copy_from_slice(b"CD001");
        let root = &mut pvd[156..190];
        root[0] = 34;
        root[2..6].copy_from_slice(&18u32.to_le_bytes());
        root[10..14].copy_from_slice(&2048u32.to_le_bytes());
        root[25] = 0x02;

        // Dir at sector 18
        let dir = &mut img[18 * 2048..19 * 2048];
        let name = b"INTRO.STR;1";
        let rec_len = 33 + name.len() + ((33 + name.len()) % 2);
        dir[0] = rec_len as u8;
        dir[2..6].copy_from_slice(&19u32.to_le_bytes());
        dir[10..14].copy_from_slice(&2048u32.to_le_bytes());
        dir[25] = 0x00;
        dir[32] = name.len() as u8;
        dir[33..33 + name.len()].copy_from_slice(name);

        let disc = DiscImage::in_memory(img, SectorSize::Iso2048);
        let files = parse_iso9660(&disc);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "/INTRO.STR");
        assert_eq!(files[0].start_sector, 19);
        assert!(find_file_for_sector(&files, 19).is_some());
    }
}
