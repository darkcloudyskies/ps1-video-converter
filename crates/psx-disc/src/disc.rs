use crate::DiscError;
use crate::cue::{parse_cue, resolve_cue_bin_path};
use crate::sector::{SYNC_PATTERN, SectorSize, SectorView};
use memmap2::Mmap;
use std::fs::File;
use std::path::{Path, PathBuf};

enum Backing {
    Mmap(Mmap),
    Memory(Vec<u8>),
}

impl Backing {
    fn as_bytes(&self) -> &[u8] {
        match self {
            Backing::Mmap(m) => m,
            Backing::Memory(v) => v,
        }
    }
}

pub struct DiscImage {
    source_path: PathBuf,
    backing: Backing,
    sector_size: SectorSize,
    sector_count: u32,
    warnings: Vec<String>,
}

impl DiscImage {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, DiscError> {
        let path = path.as_ref();
        let mut warnings = Vec::new();
        let (bin_path, explicit_sector_size) = if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("cue"))
        {
            let text = std::fs::read_to_string(path)?;
            let cue = parse_cue(&text)?;
            let first = &cue.files[0];
            let single = cue.files.len() == 1;
            let resolved = resolve_cue_bin_path(path, &first.filename, single, &mut warnings)?;
            let mode = first.tracks.first().map(|t| t.mode.sector_size());
            if cue.files.len() > 1 {
                warnings.push(format!(
                    "Multi-file CUE ({} files); reading data track file '{}'",
                    cue.files.len(),
                    first.filename
                ));
            }
            (resolved, mode)
        } else {
            (path.to_path_buf(), None)
        };

        let file = File::open(&bin_path)?;
        let mmap = unsafe { Mmap::map(&file)? };
        let sector_size = match explicit_sector_size {
            Some(s) => s,
            None => detect_sector_size(&mmap)?,
        };
        let sec_bytes = sector_size.bytes();
        let sector_count = (mmap.len() / sec_bytes) as u32;
        if !mmap.len().is_multiple_of(sec_bytes) {
            warnings.push(format!(
                "Image size {} is not an exact multiple of {} bytes; trailing {} bytes ignored",
                mmap.len(),
                sec_bytes,
                mmap.len() % sec_bytes
            ));
        }

        Ok(Self {
            source_path: bin_path,
            backing: Backing::Mmap(mmap),
            sector_size,
            sector_count,
            warnings,
        })
    }

    pub fn in_memory(data: Vec<u8>, sector_size: SectorSize) -> Self {
        let sector_count = (data.len() / sector_size.bytes()) as u32;
        Self {
            source_path: PathBuf::from("<memory>"),
            backing: Backing::Memory(data),
            sector_size,
            sector_count,
            warnings: Vec::new(),
        }
    }

    pub fn source_path(&self) -> &Path {
        &self.source_path
    }

    pub fn sector_size(&self) -> SectorSize {
        self.sector_size
    }

    pub fn sector_count(&self) -> u32 {
        self.sector_count
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn read_sector(&self, lba: u32) -> Option<SectorView<'_>> {
        if lba >= self.sector_count {
            return None;
        }
        let sz = self.sector_size.bytes();
        let start = lba as usize * sz;
        let bytes = self.backing.as_bytes();
        let slice = bytes.get(start..start + sz)?;
        Some(SectorView::from_raw(lba, slice, self.sector_size))
    }
}

fn detect_sector_size(data: &[u8]) -> Result<SectorSize, DiscError> {
    if data.len() >= 2352 * 2
        && data[0..12] == SYNC_PATTERN
        && data[2352..2352 + 12] == SYNC_PATTERN
    {
        return Ok(SectorSize::Raw2352);
    }
    if data.len() >= 2352 && data[0..12] == SYNC_PATTERN {
        return Ok(SectorSize::Raw2352);
    }
    if data.len() >= 2048 * 17 {
        let pvd = &data[16 * 2048..17 * 2048];
        if pvd[0] == 0x01 && &pvd[1..6] == b"CD001" {
            return Ok(SectorSize::Iso2048);
        }
    }
    if data.len().is_multiple_of(2352) {
        return Ok(SectorSize::Raw2352);
    }
    if data.len().is_multiple_of(2048) {
        return Ok(SectorSize::Iso2048);
    }
    if data.len().is_multiple_of(2336) {
        return Ok(SectorSize::Mode2Raw2336);
    }
    Err(DiscError::UnsupportedFormat(format!(
        "Cannot determine sector size for {}-byte image",
        data.len()
    )))
}
