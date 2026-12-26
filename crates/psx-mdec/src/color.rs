#[derive(Debug, Clone)]
pub struct YCbCrFrame {
    pub width: usize,
    pub height: usize,
    pub mb_width: usize,
    pub mb_height: usize,
    /// Full luma plane (stride = mb_width * 16), range ~[0.0, 255.0].
    pub y: Vec<f32>,
    /// Subsampled chroma blue (stride = mb_width * 8), range ~[-128.0, 127.0].
    pub cb: Vec<f32>,
    /// Subsampled chroma red (stride = mb_width * 8), range ~[-128.0, 127.0].
    pub cr: Vec<f32>,
}

impl YCbCrFrame {
    pub fn y_stride(&self) -> usize {
        self.mb_width * 16
    }

    pub fn c_stride(&self) -> usize {
        self.mb_width * 8
    }

    /// Converts to RGB24 with bilinear chroma upsampling using PSX MDEC YCbCr->RGB equations.
    pub fn to_rgb24_bilinear(&self) -> Vec<u8> {
        let y_stride = self.y_stride();
        let c_stride = self.c_stride();
        let c_w = self.mb_width * 8;
        let c_h = self.mb_height * 8;
        let mut out = vec![0u8; self.width * self.height * 3];

        for py in 0..self.height {
            let cy_f = (py as f32 + 0.5) * 0.5 - 0.5;
            let cy0 = cy_f.floor().clamp(0.0, (c_h - 1) as f32) as usize;
            let cy1 = (cy0 + 1).min(c_h - 1);
            let fy = cy_f.clamp(0.0, (c_h - 1) as f32) - cy0 as f32;

            for px in 0..self.width {
                let cx_f = (px as f32 + 0.5) * 0.5 - 0.5;
                let cx0 = cx_f.floor().clamp(0.0, (c_w - 1) as f32) as usize;
                let cx1 = (cx0 + 1).min(c_w - 1);
                let fx = cx_f.clamp(0.0, (c_w - 1) as f32) - cx0 as f32;

                let y = self.y[py * y_stride + px];
                let cb = bilerp(&self.cb, c_stride, cx0, cx1, cy0, cy1, fx, fy);
                let cr = bilerp(&self.cr, c_stride, cx0, cx1, cy0, cy1, fx, fy);

                let r = y + 1.402 * cr;
                let g = y - 0.3437 * cb - 0.7143 * cr;
                let b = y + 1.772 * cb;

                let o = (py * self.width + px) * 3;
                out[o] = clamp_u8(r);
                out[o + 1] = clamp_u8(g);
                out[o + 2] = clamp_u8(b);
            }
        }
        out
    }

    /// Exports tightly-packed 8-bit planar I420 (full range [0, 255]).
    /// Dimensions are cropped to even numbers.
    pub fn to_yuv420p_full(&self) -> Vec<u8> {
        let w = self.width & !1;
        let h = self.height & !1;
        let cw = w / 2;
        let ch = h / 2;
        let y_stride = self.y_stride();
        let c_stride = self.c_stride();

        let mut out = Vec::with_capacity(w * h + 2 * cw * ch);
        for py in 0..h {
            let row = &self.y[py * y_stride..py * y_stride + w];
            for &v in row {
                out.push(clamp_u8(v));
            }
        }
        for py in 0..ch {
            let row = &self.cb[py * c_stride..py * c_stride + cw];
            for &v in row {
                out.push(clamp_u8(v + 128.0));
            }
        }
        for py in 0..ch {
            let row = &self.cr[py * c_stride..py * c_stride + cw];
            for &v in row {
                out.push(clamp_u8(v + 128.0));
            }
        }
        out
    }

    /// Exports tightly-packed 10-bit little-endian planar YCbCr 4:2:0 (full range [0, 1023]).
    pub fn to_yuv420p10le_full(&self) -> Vec<u8> {
        let w = self.width & !1;
        let h = self.height & !1;
        let cw = w / 2;
        let ch = h / 2;
        let y_stride = self.y_stride();
        let c_stride = self.c_stride();

        let mut out = Vec::with_capacity((w * h + 2 * cw * ch) * 2);
        let scale = 1023.0f32 / 255.0f32;
        for py in 0..h {
            let row = &self.y[py * y_stride..py * y_stride + w];
            for &v in row {
                out.extend_from_slice(&clamp_u10(v * scale).to_le_bytes());
            }
        }
        for py in 0..ch {
            let row = &self.cb[py * c_stride..py * c_stride + cw];
            for &v in row {
                out.extend_from_slice(&clamp_u10((v + 128.0) * scale).to_le_bytes());
            }
        }
        for py in 0..ch {
            let row = &self.cr[py * c_stride..py * c_stride + cw];
            for &v in row {
                out.extend_from_slice(&clamp_u10((v + 128.0) * scale).to_le_bytes());
            }
        }
        out
    }
}

#[inline]
fn bilerp(plane: &[f32], stride: usize, x0: usize, x1: usize, y0: usize, y1: usize, fx: f32, fy: f32) -> f32 {
    let p00 = plane[y0 * stride + x0];
    let p10 = plane[y0 * stride + x1];
    let p01 = plane[y1 * stride + x0];
    let p11 = plane[y1 * stride + x1];
    let top = p00 + (p10 - p00) * fx;
    let bot = p01 + (p11 - p01) * fx;
    top + (bot - top) * fy
}

#[inline]
fn clamp_u8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

#[inline]
fn clamp_u10(v: f32) -> u16 {
    v.round().clamp(0.0, 1023.0) as u16
}

#[cfg(test)]
mod tests {
    use crate::decoder::decode_str_frame;
    use crate::idct::{IdctMode, idct_frame};

    fn pack_bits_16le(bits: &str) -> Vec<u8> {
        let mut bytes = Vec::new();
        for chunk in bits.as_bytes().chunks(16) {
            let mut word = 0u16;
            for &b in chunk {
                word = (word << 1) | ((b == b'1') as u16);
            }
            word <<= 16 - chunk.len();
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn decodes_synthetic_v2_solid_frame() {
        // 16x16 frame (1 macroblock), qscale=1, version=2.
        // DC Cr=0, Cb=0, Y1=0, Y2=0, Y3=0, Y4=0 -> neutral gray (128,128,128)
        let mut frame = Vec::new();
        frame.extend_from_slice(&16u16.to_le_bytes());
        frame.extend_from_slice(&0x3800u16.to_le_bytes());
        frame.extend_from_slice(&1u16.to_le_bytes());
        frame.extend_from_slice(&2u16.to_le_bytes());
        let block = "000000000010"; // 10-bit DC=0 + EOB (10)
        let mut bits = block.repeat(6);
        bits.push_str("0111111111"); // v2 end marker
        frame.extend_from_slice(&pack_bits_16le(&bits));

        let decoded = decode_str_frame(&frame, 16, 16).unwrap();
        assert!(decoded.warnings.is_empty(), "{:?}", decoded.warnings);
        let yuv = idct_frame(&decoded, IdctMode::Analytical);
        let rgb = yuv.to_rgb24_bilinear();
        assert_eq!(rgb[0], 128);
        assert_eq!(rgb[1], 128);
        assert_eq!(rgb[2], 128);
    }

    #[test]
    fn decodes_synthetic_v3_solid_frame() {
        // 16x16 frame, version=3. Chroma DC=0 is "00", Luma DC=0 is "100", EOB is "10".
        let mut frame = Vec::new();
        frame.extend_from_slice(&16u16.to_le_bytes());
        frame.extend_from_slice(&0x3800u16.to_le_bytes());
        frame.extend_from_slice(&1u16.to_le_bytes());
        frame.extend_from_slice(&3u16.to_le_bytes());
        let bits = format!("{}{}{}{}", "0010", "0010", "10010".repeat(4), "1111111111");
        frame.extend_from_slice(&pack_bits_16le(&bits));

        let decoded = decode_str_frame(&frame, 16, 16).unwrap();
        assert!(decoded.warnings.is_empty(), "{:?}", decoded.warnings);
        let yuv = idct_frame(&decoded, IdctMode::HardwareAccurate);
        let rgb = yuv.to_rgb24_bilinear();
        assert_eq!(rgb[0], 128);
        assert_eq!(rgb[1], 128);
        assert_eq!(rgb[2], 128);
    }
}
