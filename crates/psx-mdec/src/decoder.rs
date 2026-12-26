use crate::MdecError;
use crate::bitstream::BitReader16Le;
use crate::vlc::{AcToken, decode_ac, decode_v3_dc_diff};

/// Maps zig-zag index `z` (0..64) to row-major 8x8 index `y * 8 + x`.
pub const ZIGZAG_TO_NATURAL: [usize; 64] = [
     0,  1,  8, 16,  9,  2,  3, 10,
    17, 24, 32, 25, 18, 11,  4,  5,
    12, 19, 26, 33, 40, 48, 41, 34,
    27, 20, 13,  6,  7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36,
    29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46,
    53, 60, 61, 54, 47, 55, 62, 63,
];

/// Retains exact quantized DCT coefficients and per-block quantization scale
/// for downstream MDEC-aware restoration (Phase 2 QP-guided deblocking/deringing).
#[derive(Debug, Clone, Copy)]
pub struct MdecBlock {
    pub qscale: u8,
    pub coeffs: [i16; 64],
}

impl Default for MdecBlock {
    fn default() -> Self {
        Self {
            qscale: 1,
            coeffs: [0i16; 64],
        }
    }
}

/// One 16x16 macroblock stored in MDEC block order: Cr, Cb, Y1(TL), Y2(TR), Y3(BL), Y4(BR).
#[derive(Debug, Clone, Copy, Default)]
pub struct MdecMacroblock {
    pub blocks: [MdecBlock; 6],
}

impl MdecMacroblock {
    pub fn cr(&self) -> &MdecBlock { &self.blocks[0] }
    pub fn cb(&self) -> &MdecBlock { &self.blocks[1] }
    pub fn y1(&self) -> &MdecBlock { &self.blocks[2] }
    pub fn y2(&self) -> &MdecBlock { &self.blocks[3] }
    pub fn y3(&self) -> &MdecBlock { &self.blocks[4] }
    pub fn y4(&self) -> &MdecBlock { &self.blocks[5] }
}

#[derive(Debug, Clone)]
pub struct DecodedMdecFrame {
    pub width: u32,
    pub height: u32,
    pub mb_width: usize,
    pub mb_height: usize,
    pub version: u16,
    pub qscale: u16,
    /// Stored in column-major order matching STR bitstream layout: index = mb_x * mb_height + mb_y.
    pub macroblocks: Vec<MdecMacroblock>,
    pub warnings: Vec<String>,
}

pub fn decode_str_frame(data: &[u8], width: u32, height: u32) -> Result<DecodedMdecFrame, MdecError> {
    if data.len() < 8 {
        return Err(MdecError::FrameTooShort(data.len()));
    }
    let _mdec_word_count = u16::from_le_bytes([data[0], data[1]]);
    let magic = u16::from_le_bytes([data[2], data[3]]);
    if magic != 0x3800 {
        return Err(MdecError::InvalidMagic(magic));
    }
    let qscale = u16::from_le_bytes([data[4], data[5]]);
    let version = u16::from_le_bytes([data[6], data[7]]);
    if !matches!(version, 1 | 2 | 3) {
        return Err(MdecError::UnsupportedVersion(version));
    }

    let mb_width = (width as usize).div_ceil(16);
    let mb_height = (height as usize).div_ceil(16);
    let total_mbs = mb_width * mb_height;
    let mut macroblocks = vec![MdecMacroblock::default(); total_mbs];
    let mut warnings = Vec::new();

    let mut reader = BitReader16Le::new(&data[8..]);
    let mut prev_dc_cr: i16 = 0;
    let mut prev_dc_cb: i16 = 0;
    let mut prev_dc_y: i16 = 0;
    let frame_qscale = (qscale & 0x3F) as u8;

    'outer: for (mb_idx, mb) in macroblocks.iter_mut().enumerate() {
        for blk_idx in 0..6 {
            let block = &mut mb.blocks[blk_idx];
            block.qscale = frame_qscale;

            let dc = match version {
                1 | 2 => {
                    if reader.remaining_bits() < 10 {
                        warnings.push(format!(
                            "Truncated bitstream at macroblock {mb_idx} block {blk_idx}"
                        ));
                        break 'outer;
                    }
                    reader.read_signed(10) as i16
                }
                3 => {
                    let (is_luma, pred) = match blk_idx {
                        0 => (false, &mut prev_dc_cr),
                        1 => (false, &mut prev_dc_cb),
                        _ => (true, &mut prev_dc_y),
                    };
                    match decode_v3_dc_diff(&mut reader, is_luma) {
                        Ok(diff) => {
                            let val = pred.wrapping_add(diff);
                            *pred = val;
                            val
                        }
                        Err(e) => {
                            warnings.push(format!(
                                "DC decode ended early at mb {mb_idx} block {blk_idx}: {e}"
                            ));
                            break 'outer;
                        }
                    }
                }
                _ => unreachable!(),
            };
            block.coeffs[0] = dc;

            let mut zz_idx = 0usize;
            loop {
                match decode_ac(&mut reader) {
                    Ok(AcToken::EndOfBlock) => break,
                    Ok(AcToken::RunLevel { run, level }) => {
                        zz_idx += 1 + run as usize;
                        if zz_idx >= 64 {
                            warnings.push(format!(
                                "AC run overflow ({zz_idx}) at mb {mb_idx} block {blk_idx}"
                            ));
                            break 'outer;
                        }
                        // STR v1 occasionally contains (run, 0) codes; ignoring them preserves zero.
                        if level != 0 {
                            block.coeffs[ZIGZAG_TO_NATURAL[zz_idx]] = level;
                        }
                    }
                    Err(e) => {
                        warnings.push(format!(
                            "AC decode stopped at mb {mb_idx} block {blk_idx}: {e}"
                        ));
                        break 'outer;
                    }
                }
            }
        }
    }

    Ok(DecodedMdecFrame {
        width,
        height,
        mb_width,
        mb_height,
        version,
        qscale,
        macroblocks,
        warnings,
    })
}
