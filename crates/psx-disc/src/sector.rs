pub const SYNC_PATTERN: [u8; 12] = [
    0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectorSize {
    Raw2352,
    Iso2048,
    Mode2Raw2336,
}

impl SectorSize {
    pub fn bytes(self) -> usize {
        match self {
            SectorSize::Raw2352 => 2352,
            SectorSize::Iso2048 => 2048,
            SectorSize::Mode2Raw2336 => 2336,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XaSubheader {
    pub file: u8,
    pub channel: u8,
    pub submode: u8,
    pub coding_info: u8,
}

impl XaSubheader {
    pub fn is_eof(self) -> bool {
        (self.submode & 0x80) != 0
    }
    pub fn is_realtime(self) -> bool {
        (self.submode & 0x40) != 0
    }
    pub fn is_form2(self) -> bool {
        (self.submode & 0x20) != 0
    }
    pub fn is_trigger(self) -> bool {
        (self.submode & 0x10) != 0
    }
    pub fn is_data(self) -> bool {
        (self.submode & 0x08) != 0
    }
    pub fn is_audio(self) -> bool {
        (self.submode & 0x04) != 0
    }
    pub fn is_video(self) -> bool {
        (self.submode & 0x02) != 0
    }
    pub fn is_eor(self) -> bool {
        (self.submode & 0x01) != 0
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SectorView<'a> {
    pub lba: u32,
    pub mode: u8,
    pub subheader: Option<XaSubheader>,
    raw: &'a [u8],
    size: SectorSize,
}

impl<'a> SectorView<'a> {
    pub fn from_raw(lba: u32, raw: &'a [u8], size: SectorSize) -> Self {
        match size {
            SectorSize::Raw2352 => {
                let mode = raw[15];
                let subheader = if mode == 2 {
                    Some(XaSubheader {
                        file: raw[16],
                        channel: raw[17],
                        submode: raw[18],
                        coding_info: raw[19],
                    })
                } else {
                    None
                };
                Self {
                    lba,
                    mode,
                    subheader,
                    raw,
                    size,
                }
            }
            SectorSize::Mode2Raw2336 => {
                let subheader = Some(XaSubheader {
                    file: raw[0],
                    channel: raw[1],
                    submode: raw[2],
                    coding_info: raw[3],
                });
                Self {
                    lba,
                    mode: 2,
                    subheader,
                    raw,
                    size,
                }
            }
            SectorSize::Iso2048 => Self {
                lba,
                mode: 1,
                subheader: None,
                raw,
                size,
            },
        }
    }

    pub fn raw(&self) -> &'a [u8] {
        self.raw
    }

    pub fn has_valid_sync(&self) -> bool {
        match self.size {
            SectorSize::Raw2352 => self.raw.len() >= 12 && self.raw[0..12] == SYNC_PATTERN,
            _ => true,
        }
    }

    pub fn is_mode2_form2(&self) -> bool {
        self.subheader.is_some_and(XaSubheader::is_form2)
    }

    pub fn user_data(&self) -> &'a [u8] {
        match self.size {
            SectorSize::Raw2352 => {
                if self.mode == 2 {
                    if self.is_mode2_form2() {
                        &self.raw[24..2348]
                    } else {
                        &self.raw[24..2072]
                    }
                } else {
                    &self.raw[16..2064]
                }
            }
            SectorSize::Mode2Raw2336 => {
                if self.is_mode2_form2() {
                    &self.raw[8..2332]
                } else {
                    &self.raw[8..2056]
                }
            }
            SectorSize::Iso2048 => self.raw,
        }
    }
}
