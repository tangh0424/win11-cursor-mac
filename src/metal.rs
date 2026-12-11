//! 金属光泽质感。
//!
//! 思路和"立体光影"不同：不做柔和的环境光，而是模拟**镜面金属的反射带**——
//! 竖直方向按经典镀铬（chrome）曲线走：顶部亮 → 上三分之一处一道强高光 →
//! 中下部压暗 → 底边再次反光 → 边缘收一道亮线。
//! 再叠一点左上方的斜向高光，让它像"被斜着擦过"的金属。

use image::RgbaImage;

/// 到最近透明像素的距离
pub fn distance_field(mask: &[bool], width: usize, height: usize) -> Vec<f32> {
    const FAR: f32 = 1.0e6;
    let mut dist = vec![FAR; width * height];
    for index in 0..width * height {
        if !mask[index] {
            dist[index] = 0.0;
        }
    }
    let at = |x: usize, y: usize| y * width + x;
    for y in 0..height {
        for x in 0..width {
            let mut best = dist[at(x, y)];
            if x > 0 {
                best = best.min(dist[at(x - 1, y)] + 1.0);
            }
            if y > 0 {
                best = best.min(dist[at(x, y - 1)] + 1.0);
                if x > 0 {
                    best = best.min(dist[at(x - 1, y - 1)] + 1.4142);
                }
                if x + 1 < width {
                    best = best.min(dist[at(x + 1, y - 1)] + 1.4142);
                }
            }
            dist[at(x, y)] = best;
        }
    }
    for y in (0..height).rev() {
        for x in (0..width).rev() {
            let mut best = dist[at(x, y)];
            if x + 1 < width {
                best = best.min(dist[at(x + 1, y)] + 1.0);
            }
            if y + 1 < height {
                best = best.min(dist[at(x, y + 1)] + 1.0);
                if x + 1 < width {
                    best = best.min(dist[at(x + 1, y + 1)] + 1.4142);
                }
                if x > 0 {
                    best = best.min(dist[at(x - 1, y + 1)] + 1.4142);
                }
            }
            dist[at(x, y)] = best;
        }
    }
    dist
}

/// 镀铬反射曲线：t 从 0（顶部）到 1（底部），返回亮度倍率
fn chrome(t: f32) -> f32 {
    const POINTS: [(f32, f32); 8] = [
        (0.00, 1.32),
        (0.10, 1.72),
        (0.20, 1.22),
        (0.34, 1.02),
        (0.62, 0.70),
        (0.80, 0.88),
        (0.90, 1.45),
        (1.00, 1.06),
    ];
    if t <= POINTS[0].0 {
        return POINTS[0].1;
    }
    for window in POINTS.windows(2) {
        let (t0, v0) = window[0];
        let (t1, v1) = window[1];
        if t <= t1 {
            let k = (t - t0) / (t1 - t0);
            return v0 + (v1 - v0) * k;
        }
    }
    POINTS[POINTS.len() - 1].1
}

pub fn apply(image: &mut RgbaImage, rim: f32, strength: f32) {
    if strength <= 0.0 {
        return;
    }
    let width = image.width() as usize;
    let height = image.height() as usize;
    if width < 3 || height < 3 {
        return;
    }
    let mask: Vec<bool> = image.pixels().map(|pixel| pixel.0[3] > 8).collect();
    let top = (0..height).find(|&y| (0..width).any(|x| mask[y * width + x]));
    let bottom = (0..height).rev().find(|&y| (0..width).any(|x| mask[y * width + x]));
    let (Some(top), Some(bottom)) = (top, bottom) else {
        return;
    };
    let span = (bottom - top).max(1) as f32;
    let dist = distance_field(&mask, width, height);
    let light = (0.62f32, 0.78f32); // 左上方来光

    for y in 0..height {
        for x in 0..width {
            let index = y * width + x;
            let pixel = image.get_pixel(x as u32, y as u32).0;
            if pixel[3] == 0 {
                continue;
            }
            let d = dist[index];
            let t = ((y as f32) - top as f32) / span;
            // 主体用镀铬曲线；描边那一圈不参与，保持黑边/白边的身份
            if d <= rim {
                continue;
            }
            let factor = 1.0 + (chrome(t) - 1.0) * strength;

            // 斜向高光：朝左上的棱线再补一点反光
            let left = if x > 0 { dist[index - 1] } else { d };
            let right = if x + 1 < width { dist[index + 1] } else { d };
            let up = if y > 0 { dist[index - width] } else { d };
            let down = if y + 1 < height { dist[index + width] } else { d };
            let (gx, gy) = (right - left, down - up);
            let len = (gx * gx + gy * gy).sqrt();
            let (nx, ny) = if len > 1e-4 { (gx / len, gy / len) } else { (0.0, 0.0) };
            let lambert = ((nx * light.0 + ny * light.1) + 1.0) * 0.5;
            let near_edge = (1.0 - (d / (rim * 2.5 + 5.0))).clamp(0.0, 1.0);
            let gloss = (lambert - 0.55).max(0.0) / 0.45 * near_edge * strength;

            let mut color = [0f32; 3];
            for channel in 0..3 {
                let base = pixel[channel] as f32;
                let value = if factor >= 1.0 {
                    // 提亮：不直接乘（会顶到 255 发白），而是按比例往白里混，保留原色相
                    base + (255.0 - base) * ((factor - 1.0) * 0.62).clamp(0.0, 0.78)
                } else {
                    base * factor
                };
                color[channel] = value + (255.0 - value) * gloss * 0.55;
            }
            image.put_pixel(
                x as u32,
                y as u32,
                image::Rgba([
                    color[0].clamp(0.0, 255.0) as u8,
                    color[1].clamp(0.0, 255.0) as u8,
                    color[2].clamp(0.0, 255.0) as u8,
                    pixel[3],
                ]),
            );
        }
    }
}
