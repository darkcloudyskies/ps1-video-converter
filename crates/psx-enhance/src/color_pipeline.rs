use crate::chroma::YCbCr444Frame;
use psx_mdec::YCbCrFrame;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorSpaceOut {
    #[default]
    Bt601Full,
    Bt601Limited,
    Bt709Limited,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DitherMode {
    None,
    #[default]
    Bayer8x8,
    ErrorDiffusion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AspectMode {
    #[default]
    Square,
    NtscCrt,
    PalCrt,
    Force4x3,
}

impl AspectMode {
    /// Returns reduced sample aspect ratio (num, den) for FFmpeg `setsar`.
    pub fn sar(self, width: u32, height: u32) -> Option<(u32, u32)> {
        match self {
            AspectMode::Square => None,
            AspectMode::NtscCrt => Some((10, 11)),
            AspectMode::PalCrt => Some((12, 11)),
            AspectMode::Force4x3 => {
                if width == 0 || height == 0 {
                    return None;
                }
                let n = 4 * height;
                let d = 3 * width;
                let g = gcd(n, d);
                Some((n / g, d / g))
            }
        }
    }
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let t = b;
        b = a % b;
        a = t;
    }
    a.max(1)
}

const BAYER_8X8: [u8; 64] = [
     0, 32,  8, 40,  2, 34, 10, 42,
    48, 16, 56, 24, 50, 18, 58, 26,
    12, 44,  4, 36, 14, 46,  6, 38,
    60, 28, 52, 20, 62, 30, 54, 22,
     3, 35, 11, 43,  1, 33,  9, 41,
    51, 19, 59, 27, 49, 17, 57, 25,
    15, 47,  7, 39, 13, 45,  5, 37,
    63, 31, 55, 23, 61, 29, 53, 21,
];

#[inline]
fn bayer_offset(x: usize, y: usize) -> f32 {
    (BAYER_8X8[(y & 7) * 8 + (x & 7)] as f32 + 0.5) / 64.0 - 0.5
}

#[inline]
fn psx_ycbcr_to_rgb_f32(y: f32, cb: f32, cr: f32) -> (f32, f32, f32) {
    let r = (y + 1.402 * cr).clamp(0.0, 255.0);
    let g = (y - 0.3437 * cb - 0.7143 * cr).clamp(0.0, 255.0);
    let b = (y + 1.772 * cb).clamp(0.0, 255.0);
    (r, g, b)
}

#[inline]
fn convert_pixel(y: f32, cb: f32, cr: f32, cs: ColorSpaceOut, max_val: f32) -> (f32, f32, f32) {
    let (r, g, b) = psx_ycbcr_to_rgb_f32(y, cb, cr);
    let rn = r / 255.0;
    let gn = g / 255.0;
    let bn = b / 255.0;
    match cs {
        ColorSpaceOut::Bt601Full => {
            let yn = 0.299 * rn + 0.587 * gn + 0.114 * bn;
            let cbn = (bn - yn) / 1.772;
            let crn = (rn - yn) / 1.402;
            (yn * max_val, (cbn + 0.5) * max_val, (crn + 0.5) * max_val)
        }
        ColorSpaceOut::Bt601Limited => {
            let yn = 0.299 * rn + 0.587 * gn + 0.114 * bn;
            let cbn = (bn - yn) / 1.772;
            let crn = (rn - yn) / 1.402;
            let scale = max_val / 255.0;
            if max_val > 500.0 {
                (64.0 + yn * 876.0, 512.0 + cbn * 896.0, 512.0 + crn * 896.0)
            } else {
                (
                    16.0 * scale + yn * 219.0 * scale,
                    128.0 * scale + cbn * 224.0 * scale,
                    128.0 * scale + crn * 224.0 * scale,
                )
            }
        }
        ColorSpaceOut::Bt709Limited => {
            let yn = 0.2126 * rn + 0.7152 * gn + 0.0722 * bn;
            let cbn = (bn - yn) / 1.8556;
            let crn = (rn - yn) / 1.5748;
            if max_val > 500.0 {
                (64.0 + yn * 876.0, 512.0 + cbn * 896.0, 512.0 + crn * 896.0)
            } else {
                (16.0 + yn * 219.0, 128.0 + cbn * 224.0, 128.0 + crn * 224.0)
            }
        }
    }
}

fn quantize_plane_u16(
    plane: &[f32],
    w: usize,
    h: usize,
    dither: DitherMode,
    min_v: f32,
    max_v: f32,
    out: &mut Vec<u8>,
) {
    match dither {
        DitherMode::None => {
            for &v in plane {
                let q = v.round().clamp(min_v, max_v) as u16;
                out.extend_from_slice(&q.to_le_bytes());
            }
        }
        DitherMode::Bayer8x8 => {
            for y in 0..h {
                let row = y * w;
                for x in 0..w {
                    let q = (plane[row + x] + bayer_offset(x, y))
                        .round()
                        .clamp(min_v, max_v) as u16;
                    out.extend_from_slice(&q.to_le_bytes());
                }
            }
        }
        DitherMode::ErrorDiffusion => {
            let mut buf = plane.to_vec();
            for y in 0..h {
                for x in 0..w {
                    let idx = y * w + x;
                    let old = buf[idx];
                    let q = old.round().clamp(min_v, max_v);
                    let err = old - q;
                    if x + 1 < w {
                        buf[idx + 1] += err * (7.0 / 16.0);
                    }
                    if y + 1 < h {
                        if x > 0 {
                            buf[idx + w - 1] += err * (3.0 / 16.0);
                        }
                        buf[idx + w] += err * (5.0 / 16.0);
                        if x + 1 < w {
                            buf[idx + w + 1] += err * (1.0 / 16.0);
                        }
                    }
                    out.extend_from_slice(&(q as u16).to_le_bytes());
                }
            }
        }
    }
}

fn quantize_plane_u8(
    plane: &[f32],
    w: usize,
    h: usize,
    dither: DitherMode,
    min_v: f32,
    max_v: f32,
    out: &mut Vec<u8>,
) {
    match dither {
        DitherMode::None => {
            for &v in plane {
                out.push(v.round().clamp(min_v, max_v) as u8);
            }
        }
        DitherMode::Bayer8x8 => {
            for y in 0..h {
                let row = y * w;
                for x in 0..w {
                    out.push(
                        (plane[row + x] + bayer_offset(x, y))
                            .round()
                            .clamp(min_v, max_v) as u8,
                    );
                }
            }
        }
        DitherMode::ErrorDiffusion => {
            let mut buf = plane.to_vec();
            for y in 0..h {
                for x in 0..w {
                    let idx = y * w + x;
                    let old = buf[idx];
                    let q = old.round().clamp(min_v, max_v);
                    let err = old - q;
                    if x + 1 < w {
                        buf[idx + 1] += err * (7.0 / 16.0);
                    }
                    if y + 1 < h {
                        if x > 0 {
                            buf[idx + w - 1] += err * (3.0 / 16.0);
                        }
                        buf[idx + w] += err * (5.0 / 16.0);
                        if x + 1 < w {
                            buf[idx + w + 1] += err * (1.0 / 16.0);
                        }
                    }
                    out.push(q as u8);
                }
            }
        }
    }
}

fn range_bounds(cs: ColorSpaceOut, bits: u8) -> (f32, f32, f32, f32) {
    match (cs, bits) {
        (ColorSpaceOut::Bt601Full, 10) => (0.0, 1023.0, 0.0, 1023.0),
        (ColorSpaceOut::Bt601Full, 8) => (0.0, 255.0, 0.0, 255.0),
        (_, 10) => (64.0, 940.0, 64.0, 960.0),
        _ => (16.0, 235.0, 16.0, 240.0),
    }
}

pub fn pack_yuv444p10le(
    src: &YCbCr444Frame,
    cs: ColorSpaceOut,
    dither: DitherMode,
) -> Vec<u8> {
    let w = src.width & !1;
    let h = src.height & !1;
    let n = w * h;
    let mut yp = Vec::with_capacity(n);
    let mut cbp = Vec::with_capacity(n);
    let mut crp = Vec::with_capacity(n);

    for py in 0..h {
        let row = py * src.width;
        for px in 0..w {
            let i = row + px;
            let (yy, cb, cr) = convert_pixel(src.y[i], src.cb[i], src.cr[i], cs, 1023.0);
            yp.push(yy);
            cbp.push(cb);
            crp.push(cr);
        }
    }

    let (y0, y1, c0, c1) = range_bounds(cs, 10);
    let mut out = Vec::with_capacity(n * 6);
    quantize_plane_u16(&yp, w, h, dither, y0, y1, &mut out);
    quantize_plane_u16(&cbp, w, h, dither, c0, c1, &mut out);
    quantize_plane_u16(&crp, w, h, dither, c0, c1, &mut out);
    out
}

pub fn pack_yuv420p10le(src: &YCbCrFrame, cs: ColorSpaceOut, dither: DitherMode) -> Vec<u8> {
    let w = src.width & !1;
    let h = src.height & !1;
    let cw = w / 2;
    let ch = h / 2;
    let ys = src.y_stride();
    let cs_ = src.c_stride();

    let mut yp = vec![0.0f32; w * h];
    let mut cbp = vec![0.0f32; cw * ch];
    let mut crp = vec![0.0f32; cw * ch];

    for cy in 0..ch {
        for cx in 0..cw {
            let cb_in = src.cb[cy * cs_ + cx];
            let cr_in = src.cr[cy * cs_ + cx];
            let mut cb_acc = 0.0;
            let mut cr_acc = 0.0;
            for dy in 0..2 {
                for dx in 0..2 {
                    let px = cx * 2 + dx;
                    let py = cy * 2 + dy;
                    let (yy, cb, cr) =
                        convert_pixel(src.y[py * ys + px], cb_in, cr_in, cs, 1023.0);
                    yp[py * w + px] = yy;
                    cb_acc += cb;
                    cr_acc += cr;
                }
            }
            cbp[cy * cw + cx] = cb_acc * 0.25;
            crp[cy * cw + cx] = cr_acc * 0.25;
        }
    }

    let (y0, y1, c0, c1) = range_bounds(cs, 10);
    let mut out = Vec::with_capacity((w * h + 2 * cw * ch) * 2);
    quantize_plane_u16(&yp, w, h, dither, y0, y1, &mut out);
    quantize_plane_u16(&cbp, cw, ch, dither, c0, c1, &mut out);
    quantize_plane_u16(&crp, cw, ch, dither, c0, c1, &mut out);
    out
}

pub fn pack_yuv420p8(src: &YCbCrFrame, cs: ColorSpaceOut, dither: DitherMode) -> Vec<u8> {
    let w = src.width & !1;
    let h = src.height & !1;
    let cw = w / 2;
    let ch = h / 2;
    let ys = src.y_stride();
    let cs_ = src.c_stride();

    let mut yp = vec![0.0f32; w * h];
    let mut cbp = vec![0.0f32; cw * ch];
    let mut crp = vec![0.0f32; cw * ch];

    for cy in 0..ch {
        for cx in 0..cw {
            let cb_in = src.cb[cy * cs_ + cx];
            let cr_in = src.cr[cy * cs_ + cx];
            let mut cb_acc = 0.0;
            let mut cr_acc = 0.0;
            for dy in 0..2 {
                for dx in 0..2 {
                    let px = cx * 2 + dx;
                    let py = cy * 2 + dy;
                    let (yy, cb, cr) =
                        convert_pixel(src.y[py * ys + px], cb_in, cr_in, cs, 255.0);
                    yp[py * w + px] = yy;
                    cb_acc += cb;
                    cr_acc += cr;
                }
            }
            cbp[cy * cw + cx] = cb_acc * 0.25;
            crp[cy * cw + cx] = cr_acc * 0.25;
        }
    }

    let (y0, y1, c0, c1) = range_bounds(cs, 8);
    let mut out = Vec::with_capacity(w * h + 2 * cw * ch);
    quantize_plane_u8(&yp, w, h, dither, y0, y1, &mut out);
    quantize_plane_u8(&cbp, cw, ch, dither, c0, c1, &mut out);
    quantize_plane_u8(&crp, cw, ch, dither, c0, c1, &mut out);
    out
}

pub fn pack_rgb24(src: &YCbCr444Frame, dither: DitherMode) -> Vec<u8> {
    let w = src.width;
    let h = src.height;
    let mut r = Vec::with_capacity(w * h);
    let mut g = Vec::with_capacity(w * h);
    let mut b = Vec::with_capacity(w * h);
    for i in 0..w * h {
        let (rr, gg, bb) = psx_ycbcr_to_rgb_f32(src.y[i], src.cb[i], src.cr[i]);
        r.push(rr);
        g.push(gg);
        b.push(bb);
    }
    let mut rq = Vec::with_capacity(w * h);
    let mut gq = Vec::with_capacity(w * h);
    let mut bq = Vec::with_capacity(w * h);
    quantize_plane_u8(&r, w, h, dither, 0.0, 255.0, &mut rq);
    quantize_plane_u8(&g, w, h, dither, 0.0, 255.0, &mut gq);
    quantize_plane_u8(&b, w, h, dither, 0.0, 255.0, &mut bq);

    let mut out = Vec::with_capacity(w * h * 3);
    for i in 0..w * h {
        out.push(rq[i]);
        out.push(gq[i]);
        out.push(bq[i]);
    }
    out
}

pub fn pack_rgb48_be(src: &YCbCr444Frame) -> Vec<u8> {
    let scale = 65535.0f32 / 255.0f32;
    let mut out = Vec::with_capacity(src.width * src.height * 6);
    for i in 0..src.width * src.height {
        let (r, g, b) = psx_ycbcr_to_rgb_f32(src.y[i], src.cb[i], src.cr[i]);
        out.extend_from_slice(&((r * scale).round().clamp(0.0, 65535.0) as u16).to_be_bytes());
        out.extend_from_slice(&((g * scale).round().clamp(0.0, 65535.0) as u16).to_be_bytes());
        out.extend_from_slice(&((b * scale).round().clamp(0.0, 65535.0) as u16).to_be_bytes());
    }
    out
}
