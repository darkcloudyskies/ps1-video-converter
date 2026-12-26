use crate::DiscError;
use crate::sector::SectorSize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CueTrackMode {
    Mode2_2352,
    Mode1_2048,
    Mode2_2336,
    Audio,
}

impl CueTrackMode {
    pub fn sector_size(self) -> SectorSize {
        match self {
            CueTrackMode::Mode2_2352 | CueTrackMode::Audio => SectorSize::Raw2352,
            CueTrackMode::Mode1_2048 => SectorSize::Iso2048,
            CueTrackMode::Mode2_2336 => SectorSize::Mode2Raw2336,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueTrack {
    pub number: u8,
    pub mode: CueTrackMode,
    pub index01_lba: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueFileEntry {
    pub filename: String,
    pub file_type: String,
    pub tracks: Vec<CueTrack>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueFile {
    pub files: Vec<CueFileEntry>,
}

pub fn parse_cue(text: &str) -> Result<CueFile, DiscError> {
    let mut files = Vec::new();
    let mut current_file: Option<CueFileEntry> = None;
    let mut current_track: Option<CueTrack> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let upper = line.to_ascii_uppercase();
        if upper.starts_with("FILE ") {
            if let Some(track) = current_track.take()
                && let Some(file) = current_file.as_mut()
            {
                file.tracks.push(track);
            }
            if let Some(file) = current_file.take() {
                files.push(file);
            }
            let (filename, file_type) = parse_file_line(line)?;
            current_file = Some(CueFileEntry {
                filename,
                file_type,
                tracks: Vec::new(),
            });
        } else if upper.starts_with("TRACK ") {
            if let Some(track) = current_track.take()
                && let Some(file) = current_file.as_mut()
            {
                file.tracks.push(track);
            }
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() < 3 {
                return Err(DiscError::InvalidCue(format!("Malformed TRACK line: {line}")));
            }
            let number: u8 = parts[1]
                .parse()
                .map_err(|_| DiscError::InvalidCue(format!("Invalid track number: {}", parts[1])))?;
            let mode = match parts[2].to_ascii_uppercase().as_str() {
                "MODE2/2352" => CueTrackMode::Mode2_2352,
                "MODE1/2048" => CueTrackMode::Mode1_2048,
                "MODE2/2336" => CueTrackMode::Mode2_2336,
                "AUDIO" => CueTrackMode::Audio,
                other => return Err(DiscError::UnsupportedTrackMode(other.to_string())),
            };
            current_track = Some(CueTrack {
                number,
                mode,
                index01_lba: 0,
            });
        } else if upper.starts_with("INDEX ") {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 3
                && parts[1] == "01"
                && let Some(track) = current_track.as_mut()
            {
                track.index01_lba = parse_msf(parts[2])?;
            }
        }
    }

    if let Some(track) = current_track.take()
        && let Some(file) = current_file.as_mut()
    {
        file.tracks.push(track);
    }
    if let Some(file) = current_file.take() {
        files.push(file);
    }

    if files.is_empty() {
        return Err(DiscError::InvalidCue("CUE sheet contains no FILE entries".to_string()));
    }
    Ok(CueFile { files })
}

fn parse_file_line(line: &str) -> Result<(String, String), DiscError> {
    let rest = line[5..].trim();
    if let Some(after_open) = rest.strip_prefix('"') {
        let end = after_open
            .find('"')
            .ok_or_else(|| DiscError::InvalidCue(format!("Unterminated quote in FILE line: {line}")))?;
        let filename = after_open[..end].to_string();
        let file_type = after_open[end + 1..].trim().to_string();
        Ok((filename, file_type))
    } else {
        let parts: Vec<&str> = rest.split_whitespace().collect();
        if parts.is_empty() {
            return Err(DiscError::InvalidCue(format!("Empty FILE line: {line}")));
        }
        let file_type = parts.get(1).copied().unwrap_or("BINARY").to_string();
        Ok((parts[0].to_string(), file_type))
    }
}

fn parse_msf(msf: &str) -> Result<u32, DiscError> {
    let parts: Vec<&str> = msf.split(':').collect();
    if parts.len() != 3 {
        return Err(DiscError::InvalidCue(format!("Invalid MSF timestamp: {msf}")));
    }
    let m: u32 = parts[0]
        .parse()
        .map_err(|_| DiscError::InvalidCue(format!("Invalid minutes in MSF: {msf}")))?;
    let s: u32 = parts[1]
        .parse()
        .map_err(|_| DiscError::InvalidCue(format!("Invalid seconds in MSF: {msf}")))?;
    let f: u32 = parts[2]
        .parse()
        .map_err(|_| DiscError::InvalidCue(format!("Invalid frames in MSF: {msf}")))?;
    Ok((m * 60 + s) * 75 + f)
}

pub fn resolve_cue_bin_path(
    cue_path: &Path,
    expected_name: &str,
    single_file_cue: bool,
    warnings: &mut Vec<String>,
) -> Result<PathBuf, DiscError> {
    let dir = cue_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let direct = dir.join(expected_name);
    if direct.exists() {
        return Ok(direct);
    }

    if single_file_cue {
        let entries: Vec<PathBuf> = std::fs::read_dir(dir)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_file())
            .collect();

        if let Some(stem) = cue_path.file_stem().and_then(|s| s.to_str()) {
            let target_lower = format!("{stem}.bin").to_ascii_lowercase();
            if let Some(found) = entries.iter().find(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.to_ascii_lowercase() == target_lower)
            }) {
                warnings.push(format!(
                    "CUE referenced missing '{}'; using matching file '{}'",
                    expected_name,
                    found.file_name().unwrap_or_default().to_string_lossy()
                ));
                return Ok(found.clone());
            }
        }

        let bins: Vec<&PathBuf> = entries
            .iter()
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("bin"))
            })
            .collect();
        if bins.len() == 1 {
            warnings.push(format!(
                "CUE referenced missing '{}'; falling back to sole .bin file '{}'",
                expected_name,
                bins[0].file_name().unwrap_or_default().to_string_lossy()
            ));
            return Ok(bins[0].clone());
        }
    }

    Err(DiscError::MissingBinFile {
        expected: expected_name.to_string(),
        dir: dir.to_path_buf(),
    })
}
