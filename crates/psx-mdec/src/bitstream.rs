/// Reads a PS1 STR compressed bitstream stored as 16-bit little-endian words,
/// MSB-first within each 16-bit word.
pub struct BitReader16Le<'a> {
    data: &'a [u8],
    bit_pos: usize,
    total_bits: usize,
}

impl<'a> BitReader16Le<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        let total_words = data.len() / 2;
        Self {
            data: &data[..total_words * 2],
            bit_pos: 0,
            total_bits: total_words * 16,
        }
    }

    pub fn bit_pos(&self) -> usize {
        self.bit_pos
    }

    pub fn remaining_bits(&self) -> usize {
        self.total_bits.saturating_sub(self.bit_pos)
    }

    #[inline]
    fn get_bit(&self, idx: usize) -> u32 {
        if idx >= self.total_bits {
            return 0;
        }
        let word_idx = idx / 16;
        let bit_in_word = 15 - (idx % 16);
        let byte_off = word_idx * 2;
        let word = u16::from_le_bytes([self.data[byte_off], self.data[byte_off + 1]]);
        ((word >> bit_in_word) & 1) as u32
    }

    /// Peeks up to 32 bits MSB-first, zero-padded past end of stream.
    #[inline]
    pub fn peek_bits(&self, count: u8) -> u32 {
        debug_assert!(count <= 32);
        let mut val = 0u32;
        for i in 0..count as usize {
            val = (val << 1) | self.get_bit(self.bit_pos + i);
        }
        val
    }

    #[inline]
    pub fn skip_bits(&mut self, count: u8) {
        self.bit_pos = self.bit_pos.saturating_add(count as usize);
    }

    #[inline]
    pub fn read_unsigned(&mut self, count: u8) -> u32 {
        let v = self.peek_bits(count);
        self.skip_bits(count);
        v
    }

    /// Reads a two's-complement signed integer of `count` bits (1..=32).
    #[inline]
    pub fn read_signed(&mut self, count: u8) -> i32 {
        debug_assert!(count >= 1 && count <= 32);
        let raw = self.read_unsigned(count);
        let shift = 32 - count;
        ((raw << shift) as i32) >> shift
    }
}
