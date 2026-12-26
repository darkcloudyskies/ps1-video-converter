use crate::color::YCbCrFrame;
use crate::decoder::{DecodedMdecFrame, MdecBlock};
use std::f64::consts::PI;
use std::sync::OnceLock;

/// PS1 MDEC default quantization matrix (row-major 8x8).
/// Identical to MPEG-1 intra matrix except DC entry is 2 instead of 8.
pub const PSX_DEFAULT_QUANT_MATRIX: [u8; 64] = [
     2, 16, 19, 22, 26, 27, 29, 34,
    16, 16, 22, 24, 27, 29, 34, 37,
    19, 22, 26, 27, 29, 34, 34, 38,
    22, 22, 26, 27, 29, 34, 37, 40,
    22, 26, 27, 29, 32, 35, 40, 48,
    26, 27, 29, 32, 35, 40, 48, 58,
    26, 27, 29, 34, 38, 46, 56, 69,
    27, 29, 35, 38, 46, 56, 69, 83,
];

/// PS1 MDEC default 16-bit fixed-point cosine matrix (scaled by 65536).
const PSX_HW_COSINE_INT: [i32; 64] = [
    23170,  23170,  23170,  23170,  23170,  23170,  23170,  23170,
    32138,  27245,  18204,   6392,  -6393, -18205, -27246, -32139,
    30273,  12539, -12540, -30274, -30274, -12540,  12539,  30273,
    27245,  -6393, -32139, -18205,  18204,  32138,   6392, -27246,
    23170, -23171, -23171,  23170,  23170, -23171, -23171,  23170,
    18204, -32139,   6392,  27245, -27246,  -6393,  32138, -18205,
    12539, -30274,  30273, -12540, -12540,  30273, -30274,  12539,
     6392, -18205,  27245, -32139,  32138, -27246,  18204,  -6393,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IdctMode {
    /// Exact IEEE double-precision DCT-II inverse transform.
    #[default]
    Analytical,
    /// Uses the PS1 MDEC's truncated 16-bit cosine matrix divided by 65536.
    HardwareAccurate,
}

fn cosine_matrix(mode: IdctMode) -> &'static [f64; 64] {
    static ANALYTICAL: OnceLock<[f64; 64]> = OnceLock::new();
    static HARDWARE: OnceLock<[f64; 64]> = OnceLock::new();

    match mode {
        IdctMode::Analytical => ANALYTICAL.get_or_init(|| {
            let mut m = [0.0f64; 64];
            for u in 0..8 {
                let c = if u == 0 {
                    (1.0f64 / 8.0).sqrt()
                } else {
                    (2.0f64 / 8.0).sqrt()
                };
                for x in 0..8 {
                    m[u * 8 + x] = c * (((2 * x + 1) * u) as f64 * PI / 16.0).cos();
                }
            }
            m
        }),
        IdctMode::HardwareAccurate => HARDWARE.get_or_init(|| {
            let mut m = [0.0f64; 64];
            for i in 0..64 {
                m[i] = PSX_HW_COSINE_INT[i] as f64 / 65536.0;
            }
            m
        }),
    }
}

pub fn dequantize_block(block: &MdecBlock, out: &mut [f64; 64]) {
    out[0] = block.coeffs[0] as f64 * PSX_DEFAULT_QUANT_MATRIX[0] as f64;
    let qs = block.qscale as f64;
    for i in 1..64 {
        let c = block.coeffs[i];
        out[i] = if c == 0 {
            0.0
        } else {
            (c as f64 * PSX_DEFAULT_QUANT_MATRIX[i] as f64 * qs) / 8.0
        };
    }
}

/// Exact IEEE `f64` separable even-odd butterfly 2D IDCT-II.
/// Matches `cosine_matrix(IdctMode::Analytical)` to machine precision.
pub fn idct_8x8_analytical(src: &[f64; 64], dst: &mut [f64; 64]) {
    const C0: f64 = 0.35355339059327376220; // sqrt(1/8)
    const A: f64 = 0.46193976625564337807; // 0.5 * cos(pi/8)
    const B: f64 = 0.19134171618254488586; // 0.5 * cos(3*pi/8)
    const D0: f64 = 0.49039264020161522456; // 0.5 * cos(pi/16)
    const D1: f64 = 0.41573480615127261854; // 0.5 * cos(3*pi/16)
    const D2: f64 = 0.27778511650980111237; // 0.5 * cos(5*pi/16)
    const D3: f64 = 0.09754516100806413392; // 0.5 * cos(7*pi/16)

    let mut tmp = [0.0f64; 64];

    // Row-wise 1D IDCT
    for v in 0..8 {
        let r = v * 8;
        let x0 = src[r];
        let x1 = src[r + 1];
        let x2 = src[r + 2];
        let x3 = src[r + 3];
        let x4 = src[r + 4];
        let x5 = src[r + 5];
        let x6 = src[r + 6];
        let x7 = src[r + 7];

        let t0 = C0 * (x0 + x4);
        let t1 = C0 * (x0 - x4);
        let t2 = A * x2 + B * x6;
        let t3 = B * x2 - A * x6;
        let e0 = t0 + t2;
        let e1 = t1 + t3;
        let e2 = t1 - t3;
        let e3 = t0 - t2;

        let o0 = D0 * x1 + D1 * x3 + D2 * x5 + D3 * x7;
        let o1 = D1 * x1 - D3 * x3 - D0 * x5 - D2 * x7;
        let o2 = D2 * x1 - D0 * x3 + D3 * x5 + D1 * x7;
        let o3 = D3 * x1 - D2 * x3 + D1 * x5 - D0 * x7;

        tmp[r] = e0 + o0;
        tmp[r + 7] = e0 - o0;
        tmp[r + 1] = e1 + o1;
        tmp[r + 6] = e1 - o1;
        tmp[r + 2] = e2 + o2;
        tmp[r + 5] = e2 - o2;
        tmp[r + 3] = e3 + o3;
        tmp[r + 4] = e3 - o3;
    }

    // Column-wise 1D IDCT
    for x in 0..8 {
        let x0 = tmp[x];
        let x1 = tmp[8 + x];
        let x2 = tmp[16 + x];
        let x3 = tmp[24 + x];
        let x4 = tmp[32 + x];
        let x5 = tmp[40 + x];
        let x6 = tmp[48 + x];
        let x7 = tmp[56 + x];

        let t0 = C0 * (x0 + x4);
        let t1 = C0 * (x0 - x4);
        let t2 = A * x2 + B * x6;
        let t3 = B * x2 - A * x6;
        let e0 = t0 + t2;
        let e1 = t1 + t3;
        let e2 = t1 - t3;
        let e3 = t0 - t2;

        let o0 = D0 * x1 + D1 * x3 + D2 * x5 + D3 * x7;
        let o1 = D1 * x1 - D3 * x3 - D0 * x5 - D2 * x7;
        let o2 = D2 * x1 - D0 * x3 + D3 * x5 + D1 * x7;
        let o3 = D3 * x1 - D2 * x3 + D1 * x5 - D0 * x7;

        dst[x] = e0 + o0;
        dst[56 + x] = e0 - o0;
        dst[8 + x] = e1 + o1;
        dst[48 + x] = e1 - o1;
        dst[16 + x] = e2 + o2;
        dst[40 + x] = e2 - o2;
        dst[24 + x] = e3 + o3;
        dst[32 + x] = e3 - o3;
    }
}

pub fn idct_8x8(src: &[f64; 64], dst: &mut [f64; 64], mode: IdctMode) {
    if mode == IdctMode::Analytical {
        idct_8x8_analytical(src, dst);
        return;
    }
    let cos = cosine_matrix(mode);
    let mut tmp = [0.0f64; 64];

    // Row-wise 1D IDCT: tmp[v][x] = sum_u src[v][u] * cos[u][x]
    for v in 0..8 {
        let v8 = v * 8;
        for x in 0..8 {
            let mut sum = 0.0;
            for u in 0..8 {
                sum += src[v8 + u] * cos[u * 8 + x];
            }
            tmp[v8 + x] = sum;
        }
    }

    // Column-wise 1D IDCT: dst[y][x] = sum_v tmp[v][x] * cos[v][y]
    for y in 0..8 {
        for x in 0..8 {
            let mut sum = 0.0;
            for v in 0..8 {
                sum += tmp[v * 8 + x] * cos[v * 8 + y];
            }
            dst[y * 8 + x] = sum;
        }
    }
}

pub fn idct_frame(frame: &DecodedMdecFrame, mode: IdctMode) -> YCbCrFrame {
    let y_stride = frame.mb_width * 16;
    let y_height = frame.mb_height * 16;
    let c_stride = frame.mb_width * 8;
    let c_height = frame.mb_height * 8;

    let mut y_plane = vec![0.0f32; y_stride * y_height];
    let mut cb_plane = vec![0.0f32; c_stride * c_height];
    let mut cr_plane = vec![0.0f32; c_stride * c_height];

    let mut dequant = [0.0f64; 64];
    let mut spatial = [0.0f64; 64];

    for mb_x in 0..frame.mb_width {
        for mb_y in 0..frame.mb_height {
            let mb = &frame.macroblocks[mb_x * frame.mb_height + mb_y];

            // Cr
            dequantize_block(mb.cr(), &mut dequant);
            idct_8x8(&dequant, &mut spatial, mode);
            blit_block(&spatial, &mut cr_plane, c_stride, mb_x * 8, mb_y * 8, 0.0);

            // Cb
            dequantize_block(mb.cb(), &mut dequant);
            idct_8x8(&dequant, &mut spatial, mode);
            blit_block(&spatial, &mut cb_plane, c_stride, mb_x * 8, mb_y * 8, 0.0);

            // Y1 (TL), Y2 (TR), Y3 (BL), Y4 (BR)
            let offsets = [(0, 0), (8, 0), (0, 8), (8, 8)];
            for (i, (ox, oy)) in offsets.into_iter().enumerate() {
                dequantize_block(&mb.blocks[2 + i], &mut dequant);
                idct_8x8(&dequant, &mut spatial, mode);
                blit_block(
                    &spatial,
                    &mut y_plane,
                    y_stride,
                    mb_x * 16 + ox,
                    mb_y * 16 + oy,
                    128.0,
                );
            }
        }
    }

    YCbCrFrame {
        width: frame.width as usize,
        height: frame.height as usize,
        mb_width: frame.mb_width,
        mb_height: frame.mb_height,
        y: y_plane,
        cb: cb_plane,
        cr: cr_plane,
    }
}

fn blit_block(
    src: &[f64; 64],
    dst: &mut [f32],
    stride: usize,
    dst_x: usize,
    dst_y: usize,
    level_shift: f64,
) {
    for row in 0..8 {
        let d_off = (dst_y + row) * stride + dst_x;
        let s_off = row * 8;
        for col in 0..8 {
            dst[d_off + col] = (src[s_off + col] + level_shift) as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analytical_butterfly_matches_naive_cosine_matrix() {
        let mut src = [0.0f64; 64];
        for i in 0..64 {
            src[i] = ((i as f64) * 2.3 + 0.7).sin() * 150.0;
        }

        let mut fast = [0.0f64; 64];
        idct_8x8_analytical(&src, &mut fast);

        let cos = cosine_matrix(IdctMode::Analytical);
        let mut tmp = [0.0f64; 64];
        for v in 0..8 {
            let v8 = v * 8;
            for x in 0..8 {
                let mut sum = 0.0;
                for u in 0..8 {
                    sum += src[v8 + u] * cos[u * 8 + x];
                }
                tmp[v8 + x] = sum;
            }
        }
        let mut naive = [0.0f64; 64];
        for y in 0..8 {
            for x in 0..8 {
                let mut sum = 0.0;
                for v in 0..8 {
                    sum += tmp[v * 8 + x] * cos[v * 8 + y];
                }
                naive[y * 8 + x] = sum;
            }
        }

        let max_err = fast
            .iter()
            .zip(naive.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f64, f64::max);
        assert!(max_err < 1e-12, "max IDCT error vs naive: {max_err}");
    }
}
