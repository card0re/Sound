const BG: [u8; 4] = [0x1F, 0x26, 0x33, 0xFF];
const BAR: [u8; 4] = [0xF7, 0x4C, 0x00, 0xFF];
const BARS: [f32; 5] = [0.26, 0.48, 0.68, 0.42, 0.30];

pub fn rgba(size: u32) -> Vec<u8> {
    let n = size as f32;
    let radius = n * 0.22;
    let bar_w = n / 11.0;
    let gap = (n - bar_w * BARS.len() as f32) / (BARS.len() as f32 + 1.0);
    let mut img = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let cx = fx.clamp(radius, n - radius);
            let cy = fy.clamp(radius, n - radius);
            if (fx - cx).powi(2) + (fy - cy).powi(2) > radius * radius {
                continue;
            }
            let mut color = BG;
            for (i, h) in BARS.iter().enumerate() {
                let left = gap + i as f32 * (bar_w + gap);
                let half = h * n / 2.0;
                if fx >= left && fx < left + bar_w && (fy - n / 2.0).abs() <= half {
                    color = BAR;
                }
            }
            let i = ((y * size + x) * 4) as usize;
            img[i..i + 4].copy_from_slice(&color);
        }
    }
    img
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(img: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        [img[i], img[i + 1], img[i + 2], img[i + 3]]
    }

    #[test]
    fn icon_has_rounded_corners_bg_and_center_bar() {
        let s = 64;
        let img = rgba(s);
        assert_eq!(img.len(), (s * s * 4) as usize);
        assert_eq!(px(&img, s, 0, 0)[3], 0, "угол прозрачный");
        assert_eq!(px(&img, s, s / 2, 2), BG, "у самого верхнего края фон");
        assert_eq!(px(&img, s, s / 2, s / 2), BAR, "в центре — столбик");
    }
}
