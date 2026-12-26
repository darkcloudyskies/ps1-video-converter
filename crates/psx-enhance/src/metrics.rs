/// Ratio of mean absolute difference across 8-pixel block boundaries vs interior pixels.
/// Values > 1.0 indicate visible 8x8 blocking; lower is smoother across boundaries.
pub fn blockiness_index(plane: &[f32], width: usize, height: usize) -> f64 {
    let mut b_sum = 0.0f64;
    let mut b_cnt = 0u64;
    let mut i_sum = 0.0f64;
    let mut i_cnt = 0u64;

    for y in 0..height {
        let row = y * width;
        for x in 1..width {
            let d = (plane[row + x] - plane[row + x - 1]).abs() as f64;
            if x % 8 == 0 {
                b_sum += d;
                b_cnt += 1;
            } else {
                i_sum += d;
                i_cnt += 1;
            }
        }
    }
    for y in 1..height {
        let row = y * width;
        let prev = (y - 1) * width;
        for x in 0..width {
            let d = (plane[row + x] - plane[prev + x]).abs() as f64;
            if y % 8 == 0 {
                b_sum += d;
                b_cnt += 1;
            } else {
                i_sum += d;
                i_cnt += 1;
            }
        }
    }

    let b_mean = if b_cnt > 0 { b_sum / b_cnt as f64 } else { 0.0 };
    let i_mean = if i_cnt > 0 { i_sum / i_cnt as f64 } else { 1.0 };
    if i_mean < 1e-6 { 1.0 } else { b_mean / i_mean }
}

pub fn psnr_rgb24(a: &[u8], b: &[u8]) -> f64 {
    let n = a.len().min(b.len());
    if n == 0 {
        return f64::INFINITY;
    }
    let mse: f64 = a[..n]
        .iter()
        .zip(&b[..n])
        .map(|(&x, &y)| {
            let d = x as f64 - y as f64;
            d * d
        })
        .sum::<f64>()
        / n as f64;
    if mse < 1e-12 {
        f64::INFINITY
    } else {
        10.0 * (255.0f64 * 255.0 / mse).log10()
    }
}

/// Composes a side-by-side comparison PNG image (top row: full frames, bottom row: 2x center zoom).
pub fn make_side_by_side_rgb24(
    left: &[u8],
    right: &[u8],
    width: usize,
    height: usize,
) -> (u32, u32, Vec<u8>) {
    let div = 2usize;
    let out_w = width * 2 + div;
    let zoom_h = height;
    let out_h = height + div + zoom_h;
    let mut out = vec![40u8; out_w * out_h * 3];

    let put = |buf: &mut [u8], x: usize, y: usize, rgb: &[u8]| {
        let o = (y * out_w + x) * 3;
        buf[o..o + 3].copy_from_slice(rgb);
    };

    // Top row: full frames
    for y in 0..height {
        for x in 0..width {
            let s = (y * width + x) * 3;
            put(&mut out, x, y, &left[s..s + 3]);
            put(&mut out, width + div + x, y, &right[s..s + 3]);
        }
    }

    // Bottom row: 2x nearest zoom of center crop
    let crop_w = width / 2;
    let crop_h = height / 2;
    let cx0 = (width - crop_w) / 2;
    let cy0 = (height - crop_h) / 2;
    let by0 = height + div;
    for dy in 0..zoom_h {
        let sy = (cy0 + dy / 2).min(height - 1);
        for dx in 0..width {
            let sx = (cx0 + dx / 2).min(width - 1);
            let s = (sy * width + sx) * 3;
            put(&mut out, dx, by0 + dy, &left[s..s + 3]);
            put(&mut out, width + div + dx, by0 + dy, &right[s..s + 3]);
        }
    }

    (out_w as u32, out_h as u32, out)
}
