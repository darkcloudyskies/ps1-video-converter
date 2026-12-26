use psx_mdec::idct::{PSX_DEFAULT_QUANT_MATRIX, dequantize_block, idct_8x8};
use psx_mdec::{DecodedMdecFrame, IdctMode, MdecBlock, YCbCrFrame};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeblockStrength {
    Off,
    Subtle,
    #[default]
    Standard,
    Strong,
}

impl DeblockStrength {
    fn params(self) -> Option<(f64, &'static [(isize, isize)], usize)> {
        const SHIFTS_4: &[(isize, isize)] = &[(0, 0), (4, 0), (0, 4), (4, 4)];
        const SHIFTS_8: &[(isize, isize)] = &[
            (0, 0),
            (4, 0),
            (0, 4),
            (4, 4),
            (2, 2),
            (6, 2),
            (2, 6),
            (6, 6),
        ];
        match self {
            DeblockStrength::Off => None,
            DeblockStrength::Subtle => Some((0.55, SHIFTS_4, 1)),
            DeblockStrength::Standard => Some((0.95, SHIFTS_8, 1)),
            DeblockStrength::Strong => Some((1.35, SHIFTS_8, 2)),
        }
    }
}

/// Forward 2D DCT-II matching `psx_mdec::idct::idct_8x8` in `IdctMode::Analytical`,
/// implemented as a separable even-odd butterfly transform.
pub fn dct_8x8(src: &[f64; 64], dst: &mut [f64; 64]) {
    const C0: f64 = 0.35355339059327376220; // sqrt(1/8)
    const A: f64 = 0.46193976625564337807; // 0.5 * cos(pi/8)
    const B: f64 = 0.19134171618254488586; // 0.5 * cos(3*pi/8)
    const D0: f64 = 0.49039264020161522456; // 0.5 * cos(pi/16)
    const D1: f64 = 0.41573480615127261854; // 0.5 * cos(3*pi/16)
    const D2: f64 = 0.27778511650980111237; // 0.5 * cos(5*pi/16)
    const D3: f64 = 0.09754516100806413392; // 0.5 * cos(7*pi/16)

    let mut tmp = [0.0f64; 64];

    // Row-wise 1D forward DCT-II
    for y in 0..8 {
        let r = y * 8;
        let s0 = src[r];
        let s1 = src[r + 1];
        let s2 = src[r + 2];
        let s3 = src[r + 3];
        let s4 = src[r + 4];
        let s5 = src[r + 5];
        let s6 = src[r + 6];
        let s7 = src[r + 7];

        let e0 = s0 + s7;
        let e1 = s1 + s6;
        let e2 = s2 + s5;
        let e3 = s3 + s4;
        let o0 = s0 - s7;
        let o1 = s1 - s6;
        let o2 = s2 - s5;
        let o3 = s3 - s4;

        let p0 = e0 + e3;
        let p1 = e1 + e2;
        let m0 = e0 - e3;
        let m1 = e1 - e2;

        tmp[r] = C0 * (p0 + p1);
        tmp[r + 4] = C0 * (p0 - p1);
        tmp[r + 2] = A * m0 + B * m1;
        tmp[r + 6] = B * m0 - A * m1;
        tmp[r + 1] = D0 * o0 + D1 * o1 + D2 * o2 + D3 * o3;
        tmp[r + 3] = D1 * o0 - D3 * o1 - D0 * o2 - D2 * o3;
        tmp[r + 5] = D2 * o0 - D0 * o1 + D3 * o2 + D1 * o3;
        tmp[r + 7] = D3 * o0 - D2 * o1 + D1 * o2 - D0 * o3;
    }

    // Column-wise 1D forward DCT-II
    for u in 0..8 {
        let s0 = tmp[u];
        let s1 = tmp[8 + u];
        let s2 = tmp[16 + u];
        let s3 = tmp[24 + u];
        let s4 = tmp[32 + u];
        let s5 = tmp[40 + u];
        let s6 = tmp[48 + u];
        let s7 = tmp[56 + u];

        let e0 = s0 + s7;
        let e1 = s1 + s6;
        let e2 = s2 + s5;
        let e3 = s3 + s4;
        let o0 = s0 - s7;
        let o1 = s1 - s6;
        let o2 = s2 - s5;
        let o3 = s3 - s4;

        let p0 = e0 + e3;
        let p1 = e1 + e2;
        let m0 = e0 - e3;
        let m1 = e1 - e2;

        dst[u] = C0 * (p0 + p1);
        dst[32 + u] = C0 * (p0 - p1);
        dst[16 + u] = A * m0 + B * m1;
        dst[48 + u] = B * m0 - A * m1;
        dst[8 + u] = D0 * o0 + D1 * o1 + D2 * o2 + D3 * o3;
        dst[24 + u] = D1 * o0 - D3 * o1 - D0 * o2 - D2 * o3;
        dst[40 + u] = D2 * o0 - D0 * o1 + D3 * o2 + D1 * o3;
        dst[56 + u] = D3 * o0 - D2 * o1 + D1 * o2 - D0 * o3;
    }
}

/// Applies shifted/overcomplete 2D DCT non-negative garrote shrinkage followed by
/// MDEC quantization-interval POCS projection to every plane of `yuv`.
pub fn deblock_frame(mdec: &DecodedMdecFrame, yuv: &mut YCbCrFrame, mode: DeblockStrength) {
    let Some((strength, shifts, passes)) = mode.params() else {
        return;
    };

    let mb_w = mdec.mb_width;
    let mb_h = mdec.mb_height;

    // Luma plane: 2x2 blocks per macroblock, zero-centered during DCT/POCS.
    let y_w = mb_w * 16;
    let y_h = mb_h * 16;
    let mut y_blocks = vec![MdecBlock::default(); (mb_w * 2) * (mb_h * 2)];
    for mb_x in 0..mb_w {
        for mb_y in 0..mb_h {
            let mb = &mdec.macroblocks[mb_x * mb_h + mb_y];
            let bx = mb_x * 2;
            let by = mb_y * 2;
            let b_stride = mb_w * 2;
            y_blocks[by * b_stride + bx] = *mb.y1();
            y_blocks[by * b_stride + bx + 1] = *mb.y2();
            y_blocks[(by + 1) * b_stride + bx] = *mb.y3();
            y_blocks[(by + 1) * b_stride + bx + 1] = *mb.y4();
        }
    }
    for v in &mut yuv.y {
        *v -= 128.0;
    }
    deblock_plane(&mut yuv.y, y_w, y_h, &y_blocks, mb_w * 2, mb_h * 2, strength, shifts, passes);
    for v in &mut yuv.y {
        *v += 128.0;
    }

    // Chroma planes: 1x1 block per macroblock, already zero-centered.
    let c_w = mb_w * 8;
    let c_h = mb_h * 8;
    let mut cb_blocks = vec![MdecBlock::default(); mb_w * mb_h];
    let mut cr_blocks = vec![MdecBlock::default(); mb_w * mb_h];
    for mb_x in 0..mb_w {
        for mb_y in 0..mb_h {
            let mb = &mdec.macroblocks[mb_x * mb_h + mb_y];
            let idx = mb_y * mb_w + mb_x;
            cb_blocks[idx] = *mb.cb();
            cr_blocks[idx] = *mb.cr();
        }
    }
    deblock_plane(&mut yuv.cb, c_w, c_h, &cb_blocks, mb_w, mb_h, strength, shifts, passes);
    deblock_plane(&mut yuv.cr, c_w, c_h, &cr_blocks, mb_w, mb_h, strength, shifts, passes);
}

#[allow(clippy::too_many_arguments)]
fn deblock_plane(
    plane: &mut [f32],
    width: usize,
    height: usize,
    blocks: &[MdecBlock],
    blocks_w: usize,
    blocks_h: usize,
    strength: f64,
    shifts: &[(isize, isize)],
    passes: usize,
) {
    let mut acc = vec![0.0f64; width * height];
    let mut counts = vec![0u32; width * height];
    let mut patch = [0.0f64; 64];
    let mut coeffs = [0.0f64; 64];
    let mut out_patch = [0.0f64; 64];
    let mut dequant = [0.0f64; 64];

    let mut pocs_step = [0.0f64; 64];
    let mut thresh_base = [0.0f64; 64];
    for i in 0..64 {
        let s = PSX_DEFAULT_QUANT_MATRIX[i] as f64 / 8.0;
        pocs_step[i] = s;
        thresh_base[i] = strength * 0.55 * s;
    }

    let w_i = width as isize;
    let h_i = height as isize;

    for _pass in 0..passes {
        acc.fill(0.0);
        counts.fill(0);

        for &(dx, dy) in shifts {
            let bx_start: isize = -1;
            let bx_end = blocks_w as isize + 1;
            let by_start: isize = -1;
            let by_end = blocks_h as isize + 1;

            for by in by_start..by_end {
                let y0 = by * 8 - dy;
                if y0 + 8 <= 0 || y0 >= h_i {
                    continue;
                }
                for bx in bx_start..bx_end {
                    let x0 = bx * 8 - dx;
                    if x0 + 8 <= 0 || x0 >= w_i {
                        continue;
                    }

                    // Average qscale of overlapped original 8x8 blocks.
                    let mut q_sum = 0.0f64;
                    let mut q_cnt = 0.0f64;
                    let ox0 = (x0.max(0) as usize) / 8;
                    let oy0 = (y0.max(0) as usize) / 8;
                    let ox1 = (((x0 + 7).max(0) as usize) / 8).min(blocks_w - 1);
                    let oy1 = (((y0 + 7).max(0) as usize) / 8).min(blocks_h - 1);
                    for oy in oy0..=oy1 {
                        for ox in ox0..=ox1 {
                            q_sum += blocks[oy * blocks_w + ox].qscale.max(1) as f64;
                            q_cnt += 1.0;
                        }
                    }
                    let local_q = (q_sum / q_cnt.max(1.0)).max(1.0);

                    let interior = x0 >= 0 && x0 + 8 <= w_i && y0 >= 0 && y0 + 8 <= h_i;
                    if interior {
                        let ux0 = x0 as usize;
                        let uy0 = y0 as usize;
                        for r in 0..8 {
                            let row_off = (uy0 + r) * width + ux0;
                            let p_off = r * 8;
                            for c in 0..8 {
                                patch[p_off + c] = plane[row_off + c] as f64;
                            }
                        }
                    } else {
                        for r in 0..8isize {
                            let py = (y0 + r).clamp(0, h_i - 1) as usize;
                            let row_off = py * width;
                            let p_off = (r * 8) as usize;
                            for c in 0..8isize {
                                let px = (x0 + c).clamp(0, w_i - 1) as usize;
                                patch[p_off + c as usize] = plane[row_off + px] as f64;
                            }
                        }
                    }

                    dct_8x8(&patch, &mut coeffs);
                    // Non-negative garrote shrinkage on AC coefficients only.
                    for i in 1..64 {
                        let t = thresh_base[i] * local_q;
                        let c = coeffs[i];
                        coeffs[i] = if c.abs() <= t {
                            0.0
                        } else {
                            let ratio = t / c;
                            c * (1.0 - ratio * ratio)
                        };
                    }
                    idct_8x8(&coeffs, &mut out_patch, IdctMode::Analytical);

                    if interior {
                        let ux0 = x0 as usize;
                        let uy0 = y0 as usize;
                        for r in 0..8 {
                            let row_off = (uy0 + r) * width + ux0;
                            let p_off = r * 8;
                            for c in 0..8 {
                                let idx = row_off + c;
                                acc[idx] += out_patch[p_off + c];
                                counts[idx] += 1;
                            }
                        }
                    } else {
                        for r in 0..8isize {
                            let py = y0 + r;
                            if py < 0 || py >= h_i {
                                continue;
                            }
                            let row_off = py as usize * width;
                            let p_off = (r * 8) as usize;
                            for c in 0..8isize {
                                let px = x0 + c;
                                if px < 0 || px >= w_i {
                                    continue;
                                }
                                let idx = row_off + px as usize;
                                acc[idx] += out_patch[p_off + c as usize];
                                counts[idx] += 1;
                            }
                        }
                    }
                }
            }
        }

        for i in 0..plane.len() {
            if counts[i] > 0 {
                plane[i] = (acc[i] / counts[i] as f64) as f32;
            }
        }

        // POCS projection back onto each original MDEC block's quantization interval.
        for by in 0..blocks_h {
            for bx in 0..blocks_w {
                let block = &blocks[by * blocks_w + bx];
                dequantize_block(block, &mut dequant);

                for r in 0..8 {
                    let row_off = (by * 8 + r) * width + bx * 8;
                    let p_off = r * 8;
                    for c in 0..8 {
                        patch[p_off + c] = plane[row_off + c] as f64;
                    }
                }

                dct_8x8(&patch, &mut coeffs);
                let qs = block.qscale.max(1) as f64;
                coeffs[0] = coeffs[0].clamp(dequant[0] - 1.0, dequant[0] + 1.0);
                for i in 1..64 {
                    let step = pocs_step[i] * qs;
                    let bound = if block.coeffs[i] == 0 {
                        0.75 * step
                    } else {
                        0.5 * step
                    };
                    coeffs[i] = coeffs[i].clamp(dequant[i] - bound, dequant[i] + bound);
                }
                idct_8x8(&coeffs, &mut out_patch, IdctMode::Analytical);

                for r in 0..8 {
                    let row_off = (by * 8 + r) * width + bx * 8;
                    let p_off = r * 8;
                    for c in 0..8 {
                        plane[row_off + c] = out_patch[p_off + c] as f32;
                    }
                }
            }
        }
    }
}

/// Computes maximum violation outside MDEC quantization intervals across all luma & chroma blocks.
pub fn max_quantization_deviation(mdec: &DecodedMdecFrame, yuv: &YCbCrFrame) -> f64 {
    let mut max_dev = 0.0f64;
    let y_stride = yuv.y_stride();
    let c_stride = yuv.c_stride();
    let mut patch = [0.0f64; 64];
    let mut coeffs = [0.0f64; 64];
    let mut dequant = [0.0f64; 64];

    let check_block = |plane: &[f32], stride: usize, ox: usize, oy: usize, shift: f64, block: &MdecBlock, max_dev: &mut f64, patch: &mut [f64; 64], coeffs: &mut [f64; 64], dequant: &mut [f64; 64]| {
        dequantize_block(block, dequant);
        for r in 0..8 {
            for c in 0..8 {
                patch[r * 8 + c] = plane[(oy + r) * stride + ox + c] as f64 - shift;
            }
        }
        dct_8x8(patch, coeffs);
        let qs = block.qscale.max(1) as f64;
        for i in 0..64 {
            let bound = if i == 0 {
                1.0
            } else {
                let step = PSX_DEFAULT_QUANT_MATRIX[i] as f64 * qs / 8.0;
                if block.coeffs[i] == 0 {
                    0.75 * step
                } else {
                    0.5 * step
                }
            };
            let diff = (coeffs[i] - dequant[i]).abs();
            if diff > bound {
                *max_dev = max_dev.max(diff - bound);
            }
        }
    };

    for mb_x in 0..mdec.mb_width {
        for mb_y in 0..mdec.mb_height {
            let mb = &mdec.macroblocks[mb_x * mdec.mb_height + mb_y];
            check_block(&yuv.cr, c_stride, mb_x * 8, mb_y * 8, 0.0, mb.cr(), &mut max_dev, &mut patch, &mut coeffs, &mut dequant);
            check_block(&yuv.cb, c_stride, mb_x * 8, mb_y * 8, 0.0, mb.cb(), &mut max_dev, &mut patch, &mut coeffs, &mut dequant);
            let offsets = [(0, 0), (8, 0), (0, 8), (8, 8)];
            for (i, (ox, oy)) in offsets.into_iter().enumerate() {
                check_block(&yuv.y, y_stride, mb_x * 16 + ox, mb_y * 16 + oy, 128.0, &mb.blocks[2 + i], &mut max_dev, &mut patch, &mut coeffs, &mut dequant);
            }
        }
    }
    max_dev
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::blockiness_index;
    use psx_mdec::{MdecMacroblock, idct_frame};

    #[test]
    fn dct_butterfly_matches_naive_cosine_formula() {
        use std::f64::consts::PI;

        let mut src = [0.0f64; 64];
        for i in 0..64 {
            src[i] = ((i as f64) * 1.9 - 0.4).cos() * 110.0;
        }
        let mut fast = [0.0f64; 64];
        dct_8x8(&src, &mut fast);

        let mut cos = [0.0f64; 64];
        for u in 0..8 {
            let c = if u == 0 {
                (1.0f64 / 8.0).sqrt()
            } else {
                (2.0f64 / 8.0).sqrt()
            };
            for x in 0..8 {
                cos[u * 8 + x] = c * (((2 * x + 1) * u) as f64 * PI / 16.0).cos();
            }
        }
        let mut tmp = [0.0f64; 64];
        for y in 0..8 {
            for u in 0..8 {
                let mut sum = 0.0;
                for x in 0..8 {
                    sum += src[y * 8 + x] * cos[u * 8 + x];
                }
                tmp[y * 8 + u] = sum;
            }
        }
        let mut naive = [0.0f64; 64];
        for v in 0..8 {
            for u in 0..8 {
                let mut sum = 0.0;
                for y in 0..8 {
                    sum += tmp[y * 8 + u] * cos[v * 8 + y];
                }
                naive[v * 8 + u] = sum;
            }
        }

        let max_err = fast
            .iter()
            .zip(naive.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f64, f64::max);
        assert!(max_err < 1e-12, "max DCT error vs naive: {max_err}");
    }

    #[test]
    fn dct_idct_roundtrip_is_exact() {
        let mut src = [0.0f64; 64];
        for i in 0..64 {
            src[i] = ((i as f64) * 3.7).sin() * 90.0;
        }
        let mut freq = [0.0f64; 64];
        let mut dst = [0.0f64; 64];
        dct_8x8(&src, &mut freq);
        idct_8x8(&freq, &mut dst, IdctMode::Analytical);
        let max_err = src
            .iter()
            .zip(dst.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f64, f64::max);
        assert!(max_err < 1e-10, "max roundtrip error: {max_err}");
    }

    #[test]
    fn deblock_reduces_blockiness_and_obeys_pocs_bounds() {
        let mb_w = 2;
        let mb_h = 2;
        let mut mbs = vec![MdecMacroblock::default(); mb_w * mb_h];
        // Checkerboard of DC steps at high qscale=16 to create strong 8x8 block boundaries.
        for mb_x in 0..mb_w {
            for mb_y in 0..mb_h {
                let mb = &mut mbs[mb_x * mb_h + mb_y];
                for i in 0..6 {
                    mb.blocks[i].qscale = 16;
                }
                let base = if (mb_x + mb_y) % 2 == 0 { -20 } else { 20 };
                mb.blocks[2].coeffs[0] = base;
                mb.blocks[3].coeffs[0] = -base;
                mb.blocks[4].coeffs[0] = -base;
                mb.blocks[5].coeffs[0] = base;
                // Add slight interior AC energy so interior gradient is non-zero.
                for b in 2..6 {
                    mb.blocks[b].coeffs[1] = 2;
                }
            }
        }
        let frame = DecodedMdecFrame {
            width: 32,
            height: 32,
            mb_width: mb_w,
            mb_height: mb_h,
            version: 2,
            qscale: 16,
            macroblocks: mbs,
            warnings: Vec::new(),
        };
        let mut yuv = idct_frame(&frame, IdctMode::Analytical);
        let before = blockiness_index(&yuv.y, 32, 32);
        deblock_frame(&frame, &mut yuv, DeblockStrength::Standard);
        let after = blockiness_index(&yuv.y, 32, 32);
        let dev = max_quantization_deviation(&frame, &yuv);

        assert!(after < before, "expected blockiness drop: {before} -> {after}");
        assert!(dev <= 1e-4, "POCS deviation too high: {dev}");
    }
}
