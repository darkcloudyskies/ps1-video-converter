use psx_mdec::YCbCrFrame;
use std::sync::OnceLock;

const INV_2_SIGMA_S2: f32 = 1.0 / (2.0 * 0.85 * 0.85);
const INV_2_SIGMA_R2: f32 = 1.0 / (2.0 * 14.0 * 14.0);

fn spatial_1d_lut() -> &'static [[f32; 4]; 2] {
    static LUT: OnceLock<[[f32; 4]; 2]> = OnceLock::new();
    LUT.get_or_init(|| {
        let even = [1.75f32, 0.75, -0.25, -1.25].map(|d| (-d * d * INV_2_SIGMA_S2).exp());
        let odd = [1.25f32, 0.25, -0.75, -1.75].map(|d| (-d * d * INV_2_SIGMA_S2).exp());
        [even, odd]
    })
}

fn range_lut() -> &'static [f32; 1025] {
    static LUT: OnceLock<[f32; 1025]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut t = [0.0f32; 1025];
        for (i, slot) in t.iter_mut().enumerate().take(1024) {
            let d = i as f32 * 0.25;
            *slot = (-d * d * INV_2_SIGMA_R2).exp();
        }
        t[1024] = 0.0;
        t
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChromaUpsampleMode {
    Nearest,
    Bilinear,
    Bicubic,
    #[default]
    LumaGuided,
}

/// Tightly cropped 4:4:4 YCbCr frame (`y` in ~[0, 255], `cb`/`cr` in ~[-128, 127]).
#[derive(Debug, Clone)]
pub struct YCbCr444Frame {
    pub width: usize,
    pub height: usize,
    pub y: Vec<f32>,
    pub cb: Vec<f32>,
    pub cr: Vec<f32>,
}

pub fn upsample_chroma(src: &YCbCrFrame, mode: ChromaUpsampleMode) -> YCbCr444Frame {
    let w = src.width;
    let h = src.height;
    let y_stride = src.y_stride();
    let c_stride = src.c_stride();
    let c_w = src.mb_width * 8;
    let c_h = src.mb_height * 8;

    let mut y = Vec::with_capacity(w * h);
    for py in 0..h {
        y.extend_from_slice(&src.y[py * y_stride..py * y_stride + w]);
    }
    let mut cb = vec![0.0f32; w * h];
    let mut cr = vec![0.0f32; w * h];

    let y_low = if mode == ChromaUpsampleMode::LumaGuided {
        let mut yl = vec![0.0f32; c_w * c_h];
        for cy in 0..c_h {
            let sy = cy * 2;
            for cx in 0..c_w {
                let sx = cx * 2;
                let s00 = src.y[sy * y_stride + sx];
                let s10 = src.y[sy * y_stride + sx + 1];
                let s01 = src.y[(sy + 1) * y_stride + sx];
                let s11 = src.y[(sy + 1) * y_stride + sx + 1];
                yl[cy * c_w + cx] = 0.25 * (s00 + s10 + s01 + s11);
            }
        }
        Some(yl)
    } else {
        None
    };

    if mode == ChromaUpsampleMode::LumaGuided {
        let yl = y_low.as_deref().unwrap();
        let sp = spatial_1d_lut();
        let r_lut = range_lut();
        let c_w_max = c_w as isize - 1;
        let c_h_max = c_h as isize - 1;

        for py in 0..h {
            let y_base = (py as isize >> 1) - (1 - (py as isize & 1));
            let wy = sp[py & 1];
            let sy = [
                (y_base - 1).clamp(0, c_h_max) as usize,
                y_base.clamp(0, c_h_max) as usize,
                (y_base + 1).clamp(0, c_h_max) as usize,
                (y_base + 2).clamp(0, c_h_max) as usize,
            ];
            let cy_f = (py as f32 + 0.5) * 0.5 - 0.5;
            let row_px = py * w;

            for px in 0..w {
                let x_base = (px as isize >> 1) - (1 - (px as isize & 1));
                let wx = sp[px & 1];
                let sx = [
                    (x_base - 1).clamp(0, c_w_max) as usize,
                    x_base.clamp(0, c_w_max) as usize,
                    (x_base + 1).clamp(0, c_w_max) as usize,
                    (x_base + 2).clamp(0, c_w_max) as usize,
                ];
                let idx = row_px + px;
                let y_guide = y[idx];

                let mut b_sum = 0.0f32;
                let mut r_sum = 0.0f32;
                let mut w_sum = 0.0f32;
                for j in 0..4 {
                    let c_row = sy[j] * c_stride;
                    let yl_row = sy[j] * c_w;
                    let wy_j = wy[j];
                    for i in 0..4 {
                        let dy_luma = (y_guide - yl[yl_row + sx[i]]).abs();
                        let f = (dy_luma * 4.0).min(1023.9375);
                        let r_idx = f as usize;
                        let frac = f - r_idx as f32;
                        let r0 = r_lut[r_idx];
                        let r_w = r0 + (r_lut[r_idx + 1] - r0) * frac;
                        let wt = (wy_j * wx[i]) * r_w;
                        let ci = c_row + sx[i];
                        b_sum += src.cb[ci] * wt;
                        r_sum += src.cr[ci] * wt;
                        w_sum += wt;
                    }
                }

                if w_sum > 1e-6 {
                    cb[idx] = b_sum / w_sum;
                    cr[idx] = r_sum / w_sum;
                } else {
                    let cx_f = (px as f32 + 0.5) * 0.5 - 0.5;
                    cb[idx] = sample_bicubic(&src.cb, c_stride, c_w, c_h, cx_f, cy_f);
                    cr[idx] = sample_bicubic(&src.cr, c_stride, c_w, c_h, cx_f, cy_f);
                }
            }
        }
    } else {
        for py in 0..h {
            let cy_f = (py as f32 + 0.5) * 0.5 - 0.5;
            for px in 0..w {
                let cx_f = (px as f32 + 0.5) * 0.5 - 0.5;
                let idx = py * w + px;
                match mode {
                    ChromaUpsampleMode::Nearest => {
                        let cx = (px / 2).min(c_w - 1);
                        let cy = (py / 2).min(c_h - 1);
                        cb[idx] = src.cb[cy * c_stride + cx];
                        cr[idx] = src.cr[cy * c_stride + cx];
                    }
                    ChromaUpsampleMode::Bilinear => {
                        cb[idx] = sample_bilinear(&src.cb, c_stride, c_w, c_h, cx_f, cy_f);
                        cr[idx] = sample_bilinear(&src.cr, c_stride, c_w, c_h, cx_f, cy_f);
                    }
                    ChromaUpsampleMode::Bicubic => {
                        cb[idx] = sample_bicubic(&src.cb, c_stride, c_w, c_h, cx_f, cy_f);
                        cr[idx] = sample_bicubic(&src.cr, c_stride, c_w, c_h, cx_f, cy_f);
                    }
                    ChromaUpsampleMode::LumaGuided => unreachable!(),
                }
            }
        }
    }

    YCbCr444Frame {
        width: w,
        height: h,
        y,
        cb,
        cr,
    }
}

#[inline]
fn sample_bilinear(plane: &[f32], stride: usize, w: usize, h: usize, xf: f32, yf: f32) -> f32 {
    let xc = xf.clamp(0.0, (w - 1) as f32);
    let yc = yf.clamp(0.0, (h - 1) as f32);
    let x0 = xc.floor() as usize;
    let y0 = yc.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let fx = xc - x0 as f32;
    let fy = yc - y0 as f32;
    let top = plane[y0 * stride + x0] * (1.0 - fx) + plane[y0 * stride + x1] * fx;
    let bot = plane[y1 * stride + x0] * (1.0 - fx) + plane[y1 * stride + x1] * fx;
    top * (1.0 - fy) + bot * fy
}

#[inline]
fn catmull_rom(t: f32) -> f32 {
    let a = t.abs();
    if a <= 1.0 {
        (1.5 * a - 2.5) * a * a + 1.0
    } else if a < 2.0 {
        ((-0.5 * a + 2.5) * a - 4.0) * a + 2.0
    } else {
        0.0
    }
}

fn sample_bicubic(plane: &[f32], stride: usize, w: usize, h: usize, xf: f32, yf: f32) -> f32 {
    let x_base = xf.floor() as isize;
    let y_base = yf.floor() as isize;
    let mut sum = 0.0f32;
    let mut w_sum = 0.0f32;
    for dy in -1..=2isize {
        let sy = (y_base + dy).clamp(0, h as isize - 1) as usize;
        let wy = catmull_rom(yf - (y_base + dy) as f32);
        for dx in -1..=2isize {
            let sx = (x_base + dx).clamp(0, w as isize - 1) as usize;
            let wt = wy * catmull_rom(xf - (x_base + dx) as f32);
            sum += plane[sy * stride + sx] * wt;
            w_sum += wt;
        }
    }
    if w_sum.abs() > 1e-6 {
        sum / w_sum
    } else {
        sample_bilinear(plane, stride, w, h, xf, yf)
    }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn sample_joint_bilateral(
    cb: &[f32],
    cr: &[f32],
    y_low: &[f32],
    c_stride: usize,
    c_w: usize,
    c_h: usize,
    xf: f32,
    yf: f32,
    y_guide: f32,
) -> (f32, f32) {
    let x_base = xf.floor() as isize;
    let y_base = yf.floor() as isize;
    let mut b_sum = 0.0f32;
    let mut r_sum = 0.0f32;
    let mut w_sum = 0.0f32;

    for dy in -1..=2isize {
        let sy = (y_base + dy).clamp(0, c_h as isize - 1) as usize;
        let dist_y = yf - (y_base + dy) as f32;
        for dx in -1..=2isize {
            let sx = (x_base + dx).clamp(0, c_w as isize - 1) as usize;
            let dist_x = xf - (x_base + dx) as f32;
            let dy_luma = y_guide - y_low[sy * c_w + sx];
            let wt = (-(dist_x * dist_x + dist_y * dist_y) * INV_2_SIGMA_S2
                - (dy_luma * dy_luma) * INV_2_SIGMA_R2)
                .exp();
            b_sum += cb[sy * c_stride + sx] * wt;
            r_sum += cr[sy * c_stride + sx] * wt;
            w_sum += wt;
        }
    }

    if w_sum > 1e-6 {
        (b_sum / w_sum, r_sum / w_sum)
    } else {
        (
            sample_bicubic(cb, c_stride, c_w, c_h, xf, yf),
            sample_bicubic(cr, c_stride, c_w, c_h, xf, yf),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luma_guided_lut_matches_exact_exp() {
        let w = 32;
        let h = 32;
        let cw = 16;
        let ch = 16;
        let mut y = vec![0.0f32; w * h];
        let mut cb = vec![0.0f32; cw * ch];
        let mut cr = vec![0.0f32; cw * ch];
        for py in 0..h {
            for px in 0..w {
                y[py * w + px] = ((px as f32 * 0.37).sin() * 60.0
                    + (py as f32 * 0.29).cos() * 55.0
                    + 128.0)
                    .clamp(0.0, 255.0);
            }
        }
        for cy in 0..ch {
            for cx in 0..cw {
                cb[cy * cw + cx] = ((cx * 7 + cy * 3) as f32 * 0.4).sin() * 90.0;
                cr[cy * cw + cx] = ((cx * 5 + cy * 11) as f32 * 0.35).cos() * 90.0;
            }
        }
        let mut y_low = vec![0.0f32; cw * ch];
        for cy in 0..ch {
            for cx in 0..cw {
                let sy = cy * 2;
                let sx = cx * 2;
                y_low[cy * cw + cx] = 0.25
                    * (y[sy * w + sx]
                        + y[sy * w + sx + 1]
                        + y[(sy + 1) * w + sx]
                        + y[(sy + 1) * w + sx + 1]);
            }
        }
        let src = YCbCrFrame {
            width: w,
            height: h,
            mb_width: 2,
            mb_height: 2,
            y: y.clone(),
            cb: cb.clone(),
            cr: cr.clone(),
        };
        let fast = upsample_chroma(&src, ChromaUpsampleMode::LumaGuided);

        let mut max_diff = 0.0f32;
        for py in 0..h {
            let cy_f = (py as f32 + 0.5) * 0.5 - 0.5;
            for px in 0..w {
                let cx_f = (px as f32 + 0.5) * 0.5 - 0.5;
                let idx = py * w + px;
                let (eb, er) = sample_joint_bilateral(&cb, &cr, &y_low, cw, cw, ch, cx_f, cy_f, y[idx]);
                max_diff = max_diff.max((fast.cb[idx] - eb).abs());
                max_diff = max_diff.max((fast.cr[idx] - er).abs());
            }
        }
        assert!(max_diff < 0.05, "max LUT vs exp diff: {max_diff}");
    }

    #[test]
    fn luma_guided_reduces_chroma_bleed_at_sharp_edge() {
        let w = 16;
        let h = 16;
        let cw = 8;
        let ch = 8;
        let mut y = vec![0.0f32; w * h];
        let mut cb = vec![0.0f32; cw * ch];
        let mut cr = vec![0.0f32; cw * ch];
        for py in 0..h {
            for px in 0..w {
                y[py * w + px] = if px < 8 { 20.0 } else { 220.0 };
            }
        }
        for cy in 0..ch {
            for cx in 0..cw {
                cr[cy * cw + cx] = if cx < 4 { -80.0 } else { 80.0 };
                cb[cy * cw + cx] = 0.0;
            }
        }
        let src = YCbCrFrame {
            width: w,
            height: h,
            mb_width: 1,
            mb_height: 1,
            y,
            cb,
            cr,
        };
        let bil = upsample_chroma(&src, ChromaUpsampleMode::Bilinear);
        let lg = upsample_chroma(&src, ChromaUpsampleMode::LumaGuided);

        // Pixel (7, 8) is just left of the sharp step edge; true Cr is -80.
        let bil_err = (bil.cr[8 * w + 7] - (-80.0)).abs();
        let lg_err = (lg.cr[8 * w + 7] - (-80.0)).abs();
        assert!(
            lg_err < bil_err * 0.25,
            "expected less bleed: bil_err={bil_err}, lg_err={lg_err}"
        );
    }
}
