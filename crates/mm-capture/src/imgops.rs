//! Small pixel helpers for the Windows screenshot path (pure, tested on every OS).

#![cfg_attr(not(windows), allow(dead_code))]

/// A screen copy arrives as BGRA (or BGRX); JPEG wants RGB.
pub fn bgra_to_rgb(bgra: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bgra.len() / 4 * 3);
    let (pixels, _) = bgra.as_chunks::<4>();
    for px in pixels {
        out.extend_from_slice(&[px[2], px[1], px[0]]);
    }
    out
}

/// The size to shrink to so the longest side is at most `max_side` (never enlarges).
pub fn fit(w: u32, h: u32, max_side: u32) -> (u32, u32) {
    let long = w.max(h);
    if long <= max_side.max(1) || long == 0 {
        return (w.max(1), h.max(1));
    }
    let k = max_side as f64 / long as f64;
    (((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1))
}

/// Shrink an RGB image by averaging the source pixels under each target pixel (a box filter:
/// clean text at the sizes a model needs, and cheap).
pub fn downscale_rgb(src: &[u8], w: u32, h: u32, nw: u32, nh: u32) -> Vec<u8> {
    if (w, h) == (nw, nh) {
        return src.to_vec();
    }
    let mut out = Vec::with_capacity(nw as usize * nh as usize * 3);
    for ty in 0..nh {
        let (y0, y1) = (ty as u64 * h as u64 / nh as u64, ((ty as u64 + 1) * h as u64 / nh as u64).max(ty as u64 * h as u64 / nh as u64 + 1));
        for tx in 0..nw {
            let (x0, x1) = (tx as u64 * w as u64 / nw as u64, ((tx as u64 + 1) * w as u64 / nw as u64).max(tx as u64 * w as u64 / nw as u64 + 1));
            let mut acc = [0u64; 3];
            let mut n = 0u64;
            for y in y0..y1.min(h as u64) {
                for x in x0..x1.min(w as u64) {
                    let i = ((y * w as u64 + x) * 3) as usize;
                    acc[0] += src[i] as u64;
                    acc[1] += src[i + 1] as u64;
                    acc[2] += src[i + 2] as u64;
                    n += 1;
                }
            }
            let n = n.max(1);
            out.extend_from_slice(&[(acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_swap_and_alpha_goes() {
        assert_eq!(bgra_to_rgb(&[1, 2, 3, 255, 10, 20, 30, 0]), [3, 2, 1, 30, 20, 10]);
    }

    #[test]
    fn fit_keeps_the_ratio_and_never_enlarges() {
        assert_eq!(fit(2560, 1440, 1280), (1280, 720));
        assert_eq!(fit(800, 600, 1280), (800, 600));
        assert_eq!(fit(1000, 3000, 1500), (500, 1500));
        assert_eq!(fit(0, 0, 100), (1, 1));
    }

    #[test]
    fn a_box_filter_averages() {
        // 2x2 black/white checker to 1x1 is mid grey.
        let src = [0, 0, 0, 255, 255, 255, 255, 255, 255, 0, 0, 0];
        assert_eq!(downscale_rgb(&src, 2, 2, 1, 1), [127, 127, 127]);
        // Same size is a copy.
        assert_eq!(downscale_rgb(&src, 2, 2, 2, 2), src);
        // 4x1 to 2x1 averages pairs.
        let row = [0, 0, 0, 100, 100, 100, 200, 200, 200, 255, 255, 255];
        assert_eq!(downscale_rgb(&row, 4, 1, 2, 1), [50, 50, 50, 227, 227, 227]);
    }
}
