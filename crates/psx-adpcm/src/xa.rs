use serde::Serialize;

pub const SOUND_GROUPS_PER_SECTOR: usize = 18;
pub const SOUND_GROUP_BYTES: usize = 128;
pub const SAMPLES_PER_SOUND_UNIT: usize = 28;

const XA_K0: [f64; 4] = [0.0, 0.9375, 1.796875, 1.53125];
const XA_K1: [f64; 4] = [0.0, 0.0, -0.8125, -0.859375];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct XaCoding {
    pub stereo: bool,
    pub sample_rate: u32,
    pub bits_per_sample: u8,
    pub emphasis: bool,
}

impl XaCoding {
    pub fn from_byte(b: u8) -> Option<Self> {
        // Green Book CD-ROM XA reserved coding bits must be zero.
        if (b & 0x02) != 0 || (b & 0x08) != 0 || (b & 0x20) != 0 || (b & 0x80) != 0 {
            return None;
        }
        Some(Self {
            stereo: (b & 0x01) != 0,
            sample_rate: if (b & 0x04) != 0 { 18900 } else { 37800 },
            bits_per_sample: if (b & 0x10) != 0 { 8 } else { 4 },
            emphasis: (b & 0x40) != 0,
        })
    }

    pub fn channels(self) -> u16 {
        if self.stereo { 2 } else { 1 }
    }

    /// Number of PCM sample frames produced by one 2324-byte Mode 2 Form 2 audio sector.
    pub fn samples_per_sector(self) -> usize {
        let units_per_group = if self.bits_per_sample == 8 { 4 } else { 8 };
        SOUND_GROUPS_PER_SECTOR * SAMPLES_PER_SOUND_UNIT * units_per_group / self.channels() as usize
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct ChannelState {
    prev1: f64,
    prev2: f64,
}

impl ChannelState {
    #[inline]
    fn decode_sample(&mut self, shifted: i16, shift: u32, filter: usize) -> f32 {
        let unranged = (shifted >> shift) as f64;
        let sample = unranged + XA_K0[filter] * self.prev1 + XA_K1[filter] * self.prev2;
        let clamped_state = sample.clamp(-65536.0, 65535.0);
        self.prev2 = self.prev1;
        self.prev1 = clamped_state;
        (sample / 32768.0) as f32
    }
}

pub struct XaAdpcmDecoder {
    coding: XaCoding,
    left: ChannelState,
    right: ChannelState,
}

impl XaAdpcmDecoder {
    pub fn new(coding: XaCoding) -> Self {
        Self {
            coding,
            left: ChannelState::default(),
            right: ChannelState::default(),
        }
    }

    pub fn coding(&self) -> XaCoding {
        self.coding
    }

    pub fn reset(&mut self) {
        self.left = ChannelState::default();
        self.right = ChannelState::default();
    }

    /// Decodes one Mode 2 Form 2 XA audio sector payload (first 2304 bytes used)
    /// into interleaved `f32` PCM samples appended to `out`.
    pub fn decode_sector(&mut self, data: &[u8], out: &mut Vec<f32>) {
        if data.len() < SOUND_GROUPS_PER_SECTOR * SOUND_GROUP_BYTES {
            return;
        }
        let mut units = [[0i16; SAMPLES_PER_SOUND_UNIT]; 8];
        let mut params = [0u8; 8];

        for g in 0..SOUND_GROUPS_PER_SECTOR {
            let group = &data[g * SOUND_GROUP_BYTES..(g + 1) * SOUND_GROUP_BYTES];
            let pbytes = &group[0..16];
            let sbytes = &group[16..128];

            if self.coding.bits_per_sample == 4 {
                // Redundant parameter layout: 0..3 repeated at +4, 4..7 repeated at +12
                for u in 0..4 {
                    params[u] = select_param(pbytes[u], pbytes[u + 4]);
                    params[u + 4] = select_param(pbytes[u + 8], pbytes[u + 12]);
                }
                for s in 0..SAMPLES_PER_SOUND_UNIT {
                    let row = &sbytes[s * 4..s * 4 + 4];
                    for k in 0..4 {
                        let byte = row[k];
                        units[k * 2][s] = ((byte & 0x0F) as i16) << 12;
                        units[k * 2 + 1][s] = ((byte & 0xF0) as i16) << 8;
                    }
                }
                self.emit_group(8, &params, &units, out);
            } else {
                // 8-bit: units 0..3 repeated 4x across pbytes[0..16]
                for u in 0..4 {
                    params[u] = select_param(pbytes[u], pbytes[u + 4]);
                }
                for s in 0..SAMPLES_PER_SOUND_UNIT {
                    let row = &sbytes[s * 4..s * 4 + 4];
                    for k in 0..4 {
                        units[k][s] = (row[k] as i16) << 8;
                    }
                }
                self.emit_group(4, &params, &units, out);
            }
        }
    }

    fn emit_group(
        &mut self,
        unit_count: usize,
        params: &[u8; 8],
        units: &[[i16; SAMPLES_PER_SOUND_UNIT]; 8],
        out: &mut Vec<f32>,
    ) {
        let max_shift = if self.coding.bits_per_sample == 4 { 12 } else { 8 };
        let fallback_shift = if self.coding.bits_per_sample == 4 { 9 } else { 8 };

        if self.coding.stereo {
            for u in (0..unit_count).step_by(2) {
                let sl = sanitize_shift(params[u] & 0x0F, max_shift, fallback_shift);
                let fl = ((params[u] >> 4) & 0x03) as usize;
                let sr = sanitize_shift(params[u + 1] & 0x0F, max_shift, fallback_shift);
                let fr = ((params[u + 1] >> 4) & 0x03) as usize;

                for s in 0..SAMPLES_PER_SOUND_UNIT {
                    let l = self.left.decode_sample(units[u][s], sl, fl);
                    let r = self.right.decode_sample(units[u + 1][s], sr, fr);
                    out.push(l);
                    out.push(r);
                }
            }
        } else {
            for u in 0..unit_count {
                let shift = sanitize_shift(params[u] & 0x0F, max_shift, fallback_shift);
                let filter = ((params[u] >> 4) & 0x03) as usize;
                for s in 0..SAMPLES_PER_SOUND_UNIT {
                    let m = self.left.decode_sample(units[u][s], shift, filter);
                    out.push(m);
                }
            }
        }
    }
}

#[inline]
fn sanitize_shift(raw: u8, max_shift: u8, fallback: u8) -> u32 {
    if raw > max_shift {
        fallback as u32
    } else {
        raw as u32
    }
}

#[inline]
fn select_param(a: u8, b: u8) -> u8 {
    // Prefer valid range & filter byte when redundant copies disagree.
    let a_ok = (a >> 4) < 4;
    let b_ok = (b >> 4) < 4;
    if a == b || a_ok {
        a
    } else if b_ok {
        b
    } else {
        a & 0x3F
    }
}

pub fn f32_to_i16_clamped(samples: &[f32]) -> Vec<i16> {
    samples
        .iter()
        .map(|&s| (s * 32768.0).round().clamp(-32768.0, 32767.0) as i16)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_coding_byte() {
        let c = XaCoding::from_byte(0x01).unwrap();
        assert!(c.stereo);
        assert_eq!(c.sample_rate, 37800);
        assert_eq!(c.bits_per_sample, 4);
        assert_eq!(c.samples_per_sector(), 2016);

        let m = XaCoding::from_byte(0x04).unwrap();
        assert!(!m.stereo);
        assert_eq!(m.sample_rate, 18900);
        assert_eq!(m.samples_per_sector(), 4032);
    }

    #[test]
    fn silent_sector_decodes_to_zero() {
        let coding = XaCoding::from_byte(0x01).unwrap();
        let mut dec = XaAdpcmDecoder::new(coding);
        let sector = vec![0u8; 2324];
        let mut out = Vec::new();
        dec.decode_sector(&sector, &mut out);
        assert_eq!(out.len(), 2016 * 2);
        assert!(out.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn decodes_4bit_impulse_with_filter() {
        let coding = XaCoding::from_byte(0x00).unwrap(); // mono 37.8kHz 4-bit
        let mut dec = XaAdpcmDecoder::new(coding);
        let mut sector = vec![0u8; 2324];
        // Unit 0 filter=1 (K0=0.9375, K1=0), shift=0
        sector[0] = 0x10;
        sector[4] = 0x10;
        // Sample 0 of unit 0 = +1 -> (1 << 12) = 4096
        sector[16] = 0x01;
        let mut out = Vec::new();
        dec.decode_sector(&sector, &mut out);
        let s0 = (out[0] * 32768.0).round() as i32;
        let s1 = (out[1] * 32768.0).round() as i32;
        assert_eq!(s0, 4096);
        assert_eq!(s1, (4096.0 * 0.9375f64).round() as i32);
    }
}
