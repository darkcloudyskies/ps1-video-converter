pub const STR_VIDEO_MAGIC: u32 = 0x8001_0160;
pub const STR_CHUNK_DATA_OFFSET: usize = 32;
pub const STR_CHUNK_DATA_SIZE: usize = 2016;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StrVideoSectorHeader {
    pub chunk_index: u16,
    pub chunk_count: u16,
    pub frame_number: u32,
    pub demux_size: u32,
    pub width: u16,
    pub height: u16,
    pub mdec_code_count: u16,
    pub qscale: u16,
    pub version: u16,
}

impl StrVideoSectorHeader {
    pub fn parse(user_data: &[u8]) -> Option<Self> {
        if user_data.len() < 32 {
            return None;
        }
        let magic = u32::from_le_bytes([user_data[0], user_data[1], user_data[2], user_data[3]]);
        if magic != STR_VIDEO_MAGIC {
            return None;
        }
        let chunk_index = u16::from_le_bytes([user_data[4], user_data[5]]);
        let chunk_count = u16::from_le_bytes([user_data[6], user_data[7]]);
        if chunk_count == 0 || chunk_count > 200 || chunk_index >= chunk_count {
            return None;
        }
        let frame_number =
            u32::from_le_bytes([user_data[8], user_data[9], user_data[10], user_data[11]]);
        let demux_size =
            u32::from_le_bytes([user_data[12], user_data[13], user_data[14], user_data[15]]);
        if demux_size > chunk_count as u32 * STR_CHUNK_DATA_SIZE as u32 {
            return None;
        }
        let width = u16::from_le_bytes([user_data[16], user_data[17]]);
        let height = u16::from_le_bytes([user_data[18], user_data[19]]);
        if width == 0 || height == 0 || width > 1024 || height > 1024 {
            return None;
        }
        let mdec_code_count = u16::from_le_bytes([user_data[20], user_data[21]]);
        let magic_3800 = u16::from_le_bytes([user_data[22], user_data[23]]);
        if magic_3800 != 0x3800 {
            return None;
        }
        let qscale = u16::from_le_bytes([user_data[24], user_data[25]]);
        let version = u16::from_le_bytes([user_data[26], user_data[27]]);
        if !matches!(version, 1 | 2 | 3) {
            return None;
        }
        Some(Self {
            chunk_index,
            chunk_count,
            frame_number,
            demux_size,
            width,
            height,
            mdec_code_count,
            qscale,
            version,
        })
    }
}
