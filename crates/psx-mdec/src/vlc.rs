use crate::MdecError;
use crate::bitstream::BitReader16Le;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcToken {
    EndOfBlock,
    RunLevel { run: u8, level: i16 },
}

#[derive(Debug, Clone, Copy)]
struct AcVlcEntry {
    code: u16,
    len: u8, // length WITHOUT sign bit
    run: u8,
    abs_level: u8,
}

const fn e(code: u16, len: u8, run: u8, abs_level: u8) -> AcVlcEntry {
    AcVlcEntry {
        code,
        len,
        run,
        abs_level,
    }
}

/// Complete 111-entry MPEG-1 / PS1 STR AC VLC table (prefix without sign bit).
const AC_VLC_TABLE: [AcVlcEntry; 111] = [
    // len 2
    e(0b11, 2, 0, 1),
    // len 3
    e(0b011, 3, 1, 1),
    // len 4
    e(0b0100, 4, 0, 2),
    e(0b0101, 4, 2, 1),
    // len 5
    e(0b00101, 5, 0, 3),
    e(0b00110, 5, 4, 1),
    e(0b00111, 5, 3, 1),
    // len 6
    e(0b000100, 6, 7, 1),
    e(0b000101, 6, 6, 1),
    e(0b000110, 6, 1, 2),
    e(0b000111, 6, 5, 1),
    // len 7
    e(0b0000100, 7, 2, 2),
    e(0b0000101, 7, 9, 1),
    e(0b0000110, 7, 0, 4),
    e(0b0000111, 7, 8, 1),
    // len 8
    e(0b00100000, 8, 13, 1),
    e(0b00100001, 8, 0, 6),
    e(0b00100010, 8, 12, 1),
    e(0b00100011, 8, 11, 1),
    e(0b00100100, 8, 3, 2),
    e(0b00100101, 8, 1, 3),
    e(0b00100110, 8, 0, 5),
    e(0b00100111, 8, 10, 1),
    // len 10
    e(0b0000001000, 10, 16, 1),
    e(0b0000001001, 10, 5, 2),
    e(0b0000001010, 10, 0, 7),
    e(0b0000001011, 10, 2, 3),
    e(0b0000001100, 10, 1, 4),
    e(0b0000001101, 10, 15, 1),
    e(0b0000001110, 10, 14, 1),
    e(0b0000001111, 10, 4, 2),
    // len 12
    e(0b000000010000, 12, 0, 11),
    e(0b000000010001, 12, 8, 2),
    e(0b000000010010, 12, 4, 3),
    e(0b000000010011, 12, 0, 10),
    e(0b000000010100, 12, 2, 4),
    e(0b000000010101, 12, 7, 2),
    e(0b000000010110, 12, 21, 1),
    e(0b000000010111, 12, 20, 1),
    e(0b000000011000, 12, 0, 9),
    e(0b000000011001, 12, 19, 1),
    e(0b000000011010, 12, 18, 1),
    e(0b000000011011, 12, 1, 5),
    e(0b000000011100, 12, 3, 3),
    e(0b000000011101, 12, 0, 8),
    e(0b000000011110, 12, 6, 2),
    e(0b000000011111, 12, 17, 1),
    // len 13
    e(0b0000000010000, 13, 10, 2),
    e(0b0000000010001, 13, 9, 2),
    e(0b0000000010010, 13, 5, 3),
    e(0b0000000010011, 13, 3, 4),
    e(0b0000000010100, 13, 2, 5),
    e(0b0000000010101, 13, 1, 7),
    e(0b0000000010110, 13, 1, 6),
    e(0b0000000010111, 13, 0, 15),
    e(0b0000000011000, 13, 0, 14),
    e(0b0000000011001, 13, 0, 13),
    e(0b0000000011010, 13, 0, 12),
    e(0b0000000011011, 13, 26, 1),
    e(0b0000000011100, 13, 25, 1),
    e(0b0000000011101, 13, 24, 1),
    e(0b0000000011110, 13, 23, 1),
    e(0b0000000011111, 13, 22, 1),
    // len 14
    e(0b00000000010000, 14, 0, 31),
    e(0b00000000010001, 14, 0, 30),
    e(0b00000000010010, 14, 0, 29),
    e(0b00000000010011, 14, 0, 28),
    e(0b00000000010100, 14, 0, 27),
    e(0b00000000010101, 14, 0, 26),
    e(0b00000000010110, 14, 0, 25),
    e(0b00000000010111, 14, 0, 24),
    e(0b00000000011000, 14, 0, 23),
    e(0b00000000011001, 14, 0, 22),
    e(0b00000000011010, 14, 0, 21),
    e(0b00000000011011, 14, 0, 20),
    e(0b00000000011100, 14, 0, 19),
    e(0b00000000011101, 14, 0, 18),
    e(0b00000000011110, 14, 0, 17),
    e(0b00000000011111, 14, 0, 16),
    // len 15
    e(0b000000000010000, 15, 0, 40),
    e(0b000000000010001, 15, 0, 39),
    e(0b000000000010010, 15, 0, 38),
    e(0b000000000010011, 15, 0, 37),
    e(0b000000000010100, 15, 0, 36),
    e(0b000000000010101, 15, 0, 35),
    e(0b000000000010110, 15, 0, 34),
    e(0b000000000010111, 15, 0, 33),
    e(0b000000000011000, 15, 0, 32),
    e(0b000000000011001, 15, 1, 14),
    e(0b000000000011010, 15, 1, 13),
    e(0b000000000011011, 15, 1, 12),
    e(0b000000000011100, 15, 1, 11),
    e(0b000000000011101, 15, 1, 10),
    e(0b000000000011110, 15, 1, 9),
    e(0b000000000011111, 15, 1, 8),
    // len 16
    e(0b0000000000010000, 16, 1, 18),
    e(0b0000000000010001, 16, 1, 17),
    e(0b0000000000010010, 16, 1, 16),
    e(0b0000000000010011, 16, 1, 15),
    e(0b0000000000010100, 16, 6, 3),
    e(0b0000000000010101, 16, 16, 2),
    e(0b0000000000010110, 16, 15, 2),
    e(0b0000000000010111, 16, 14, 2),
    e(0b0000000000011000, 16, 13, 2),
    e(0b0000000000011001, 16, 12, 2),
    e(0b0000000000011010, 16, 11, 2),
    e(0b0000000000011011, 16, 31, 1),
    e(0b0000000000011100, 16, 30, 1),
    e(0b0000000000011101, 16, 29, 1),
    e(0b0000000000011110, 16, 28, 1),
    e(0b0000000000011111, 16, 27, 1),
];

pub fn decode_ac(reader: &mut BitReader16Le<'_>) -> Result<AcToken, MdecError> {
    if reader.remaining_bits() == 0 {
        return Err(MdecError::UnexpectedEof(reader.bit_pos()));
    }
    let peek16 = reader.peek_bits(16) as u16;

    // Fast path for EOB (10) and Escape (000001)
    if (peek16 >> 14) == 0b10 {
        reader.skip_bits(2);
        return Ok(AcToken::EndOfBlock);
    }
    if (peek16 >> 10) == 0b000001 {
        if reader.remaining_bits() < 22 {
            return Err(MdecError::UnexpectedEof(reader.bit_pos()));
        }
        reader.skip_bits(6);
        let run = reader.read_unsigned(6) as u8;
        let level = reader.read_signed(10) as i16;
        return Ok(AcToken::RunLevel { run, level });
    }

    for entry in &AC_VLC_TABLE {
        let shift = 16 - entry.len;
        if (peek16 >> shift) == entry.code {
            reader.skip_bits(entry.len);
            let sign = reader.read_unsigned(1);
            let level = if sign != 0 {
                -(entry.abs_level as i16)
            } else {
                entry.abs_level as i16
            };
            return Ok(AcToken::RunLevel {
                run: entry.run,
                level,
            });
        }
    }

    Err(MdecError::InvalidVlc(reader.bit_pos()))
}

#[derive(Debug, Clone, Copy)]
struct DcVlcEntry {
    code: u8,
    len: u8,
    size: u8,
}

const V3_DC_CHROMA: [DcVlcEntry; 9] = [
    DcVlcEntry { code: 0b00, len: 2, size: 0 },
    DcVlcEntry { code: 0b01, len: 2, size: 1 },
    DcVlcEntry { code: 0b10, len: 2, size: 2 },
    DcVlcEntry { code: 0b110, len: 3, size: 3 },
    DcVlcEntry { code: 0b1110, len: 4, size: 4 },
    DcVlcEntry { code: 0b11110, len: 5, size: 5 },
    DcVlcEntry { code: 0b111110, len: 6, size: 6 },
    DcVlcEntry { code: 0b1111110, len: 7, size: 7 },
    DcVlcEntry { code: 0b11111110, len: 8, size: 8 },
];

const V3_DC_LUMA: [DcVlcEntry; 9] = [
    DcVlcEntry { code: 0b100, len: 3, size: 0 },
    DcVlcEntry { code: 0b00, len: 2, size: 1 },
    DcVlcEntry { code: 0b01, len: 2, size: 2 },
    DcVlcEntry { code: 0b101, len: 3, size: 3 },
    DcVlcEntry { code: 0b110, len: 3, size: 4 },
    DcVlcEntry { code: 0b1110, len: 4, size: 5 },
    DcVlcEntry { code: 0b11110, len: 5, size: 6 },
    DcVlcEntry { code: 0b111110, len: 6, size: 7 },
    DcVlcEntry { code: 0b1111110, len: 7, size: 8 },
];

/// Decodes a STR v3 differential DC value (scaled by 4 to 10-bit precision).
pub fn decode_v3_dc_diff(reader: &mut BitReader16Le<'_>, is_luma: bool) -> Result<i16, MdecError> {
    if reader.remaining_bits() < 2 {
        return Err(MdecError::UnexpectedEof(reader.bit_pos()));
    }
    let peek8 = reader.peek_bits(8) as u8;
    let table = if is_luma { &V3_DC_LUMA } else { &V3_DC_CHROMA };
    for entry in table {
        let shift = 8 - entry.len;
        if (peek8 >> shift) == entry.code {
            reader.skip_bits(entry.len);
            if entry.size == 0 {
                return Ok(0);
            }
            let v = reader.read_unsigned(entry.size) as i32;
            let half = 1i32 << (entry.size - 1);
            let diff = if (v & half) != 0 {
                v
            } else {
                v - ((1i32 << entry.size) - 1)
            };
            return Ok((diff * 4) as i16);
        }
    }
    Err(MdecError::InvalidVlc(reader.bit_pos()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_table_has_no_prefix_collisions() {
        for (i, a) in AC_VLC_TABLE.iter().enumerate() {
            for (j, b) in AC_VLC_TABLE.iter().enumerate() {
                if i == j {
                    continue;
                }
                let min_len = a.len.min(b.len);
                let pa = a.code >> (a.len - min_len);
                let pb = b.code >> (b.len - min_len);
                assert_ne!(pa, pb, "Prefix collision between entries {i} and {j}");
            }
            // Check no collision with EOB (10) or ESC (000001)
            if a.len >= 2 {
                assert_ne!(a.code >> (a.len - 2), 0b10, "Entry {i} collides with EOB");
            }
            if a.len >= 6 {
                assert_ne!(a.code >> (a.len - 6), 0b000001, "Entry {i} collides with ESC");
            }
        }
    }

    #[test]
    fn ac_round_trip_and_escape() {
        // 110 (0, +1), 111 (0, -1), 000001 000011 1111111011 (run=3, level=-5), 10 (EOB)
        let bits = "11011100000100001111111110111000";
        let mut bytes = Vec::new();
        for chunk in bits.as_bytes().chunks(16) {
            let mut word = 0u16;
            for &b in chunk {
                word = (word << 1) | ((b == b'1') as u16);
            }
            word <<= 16 - chunk.len();
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        let mut r = BitReader16Le::new(&bytes);
        assert_eq!(decode_ac(&mut r).unwrap(), AcToken::RunLevel { run: 0, level: 1 });
        assert_eq!(decode_ac(&mut r).unwrap(), AcToken::RunLevel { run: 0, level: -1 });
        assert_eq!(decode_ac(&mut r).unwrap(), AcToken::RunLevel { run: 3, level: -5 });
        assert_eq!(decode_ac(&mut r).unwrap(), AcToken::EndOfBlock);
    }

    #[test]
    fn v3_dc_tables_have_no_prefix_collisions() {
        for table in [&V3_DC_CHROMA, &V3_DC_LUMA] {
            for (i, a) in table.iter().enumerate() {
                for (j, b) in table.iter().enumerate() {
                    if i == j {
                        continue;
                    }
                    let min_len = a.len.min(b.len);
                    assert_ne!(a.code >> (a.len - min_len), b.code >> (b.len - min_len));
                }
            }
        }
    }
}
