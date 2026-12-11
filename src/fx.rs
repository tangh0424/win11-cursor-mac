//! 另外几种"一眼能看出区别"的质感：
//!   glow   霓虹外发光：轮廓外补一层同色光晕
//!   shadow 硬投影：向右下偏移的实心黑影，光标像浮在桌面上
//!   bold   粗描边：把描边加粗一圈
//!   wire   线框：主体变半透明，只留描边，像工程图
//!
//! 都用 alpha 遮罩 + 距离场实现，不改动主体形状；描边颜色沿用素材自己的。

use image::RgbaImage;
use std::collections::HashMap;

fn mask_of(image: &RgbaImage) -> Vec<bool> {
    image.pixels().map(|pixel| pixel.0[3] > 8).collect()
}

/// 距离场：mask=true 的像素算"内部"，返回每个像素到最近的 false 像素的距离
fn distance_to(mask: &[bool], width: usize, height: usize, inside_is_true: bool) -> Vec<f32> {
    let prepared: Vec<bool> = mask
        .iter()
        .map(|&value| if inside_is_true { value } else { !value })
        .collect();
    crate::metal::distance_field(&prepared, width, height)
}

fn color_distance(pixel: [u8; 4], color: (u8, u8, u8)) -> i32 {
    let dr = pixel[0] as i32 - color.0 as i32;
    let dg = pixel[1] as i32 - color.1 as i32;
    let db = pixel[2] as i32 - color.2 as i32;
    dr * dr + dg * dg + db * db
}

fn dominant_color(image: &RgbaImage) -> (u8, u8, u8) {
    let mut counts: HashMap<(u8, u8, u8), usize> = HashMap::new();
    for pixel in image.pixels() {
        let [r, g, b, a] = pixel.0;
        if a > 240 {
            *counts.entry((r / 8 * 8, g / 8 * 8, b / 8 * 8)).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .max_by_key(|(_, count)| *count)
        .map(|(color, _)| color)
        .unwrap_or((200, 200, 200))
}

/// 霓虹外发光
pub fn glow(image: &mut RgbaImage, strength: f32) {
    let width = image.width() as usize;
    let height = image.height() as usize;
    let mask = mask_of(image);
    let outside = distance_to(&mask, width, height, false);
    let (r, g, b) = dominant_color(image);
    let radius = (2.6 * 2.0 * strength).max(2.5);
    let mut glow_layer = RgbaImage::new(image.width(), image.height());
    for y in 0..height {
        for x in 0..width {
            let index = y * width + x;
            if mask[index] {
                continue;
            }
            let distance = outside[index];
            if distance > radius {
                continue;
            }
            let falloff = 1.0 - distance / radius;
            let alpha = (falloff.powf(1.6) * 175.0 * strength).clamp(0.0, 235.0) as u8;
            glow_layer.put_pixel(x as u32, y as u32, image::Rgba([r, g, b, alpha]));
        }
    }
    // 光晕垫在光标下面
    let base = image.clone();
    for y in 0..height {
        for x in 0..width {
            let glow_pixel = glow_layer.get_pixel(x as u32, y as u32).0;
            if glow_pixel[3] == 0 {
                continue;
            }
            let under = base.get_pixel(x as u32, y as u32).0;
            let glow_alpha = glow_pixel[3] as f32 / 255.0;
            let base_alpha = under[3] as f32 / 255.0;
            let out_alpha = glow_alpha + base_alpha * (1.0 - glow_alpha);
            if out_alpha <= 0.0 {
                continue;
            }
            let mix = |glow: u8, base_value: u8| -> u8 {
                let value = (glow as f32 * glow_alpha
                    + base_value as f32 * base_alpha * (1.0 - glow_alpha))
                    / out_alpha;
                value.clamp(0.0, 255.0) as u8
            };
            image.put_pixel(
                x as u32,
                y as u32,
                image::Rgba([
                    mix(glow_pixel[0], under[0]),
                    mix(glow_pixel[1], under[1]),
                    mix(glow_pixel[2], under[2]),
                    (out_alpha * 255.0).clamp(0.0, 255.0) as u8,
                ]),
            );
        }
    }
}

/// 硬投影（不模糊，向右下偏移）
pub fn shadow(image: &mut RgbaImage, rim: f32, strength: f32) {
    let width = image.width() as usize;
    let height = image.height() as usize;
    let mask = mask_of(image);
    let offset_x = (rim * 1.1).round().max(1.0) as i64;
    let offset_y = (rim * 1.7).round().max(1.0) as i64;
    let alpha = (110.0 * strength).clamp(0.0, 200.0) as u8;
    let base = image.clone();
    for y in 0..height {
        for x in 0..width {
            if !mask[y * width + x] {
                continue;
            }
            let nx = x as i64 + offset_x;
            let ny = y as i64 + offset_y;
            if nx < 0 || ny < 0 || nx >= width as i64 || ny >= height as i64 {
                continue;
            }
            let (nx, ny) = (nx as usize, ny as usize);
            if mask[ny * width + nx] {
                continue; // 不覆盖光标本体
            }
            let target = base.get_pixel(nx as u32, ny as u32).0;
            let shadow_alpha = alpha as f32 / 255.0;
            let target_alpha = target[3] as f32 / 255.0;
            let out_alpha = shadow_alpha + target_alpha * (1.0 - shadow_alpha);
            let mix = |s: u8, t: u8| -> u8 {
                ((s as f32 * shadow_alpha + t as f32 * target_alpha * (1.0 - shadow_alpha)) / out_alpha)
                    .clamp(0.0, 255.0) as u8
            };
            image.put_pixel(
                nx as u32,
                ny as u32,
                image::Rgba([
                    mix(0, target[0]),
                    mix(0, target[1]),
                    mix(0, target[2]),
                    (out_alpha * 255.0).clamp(0.0, 255.0) as u8,
                ]),
            );
        }
    }
}

/// 粗描边：把轮廓向外加粗
pub fn bold(image: &mut RgbaImage, outline: (u8, u8, u8), rim: f32, strength: f32) {
    let width = image.width() as usize;
    let height = image.height() as usize;
    let mask = mask_of(image);
    let outside = distance_to(&mask, width, height, false);
    let grow = (rim * 0.9 * strength).max(0.8);
    for y in 0..height {
        for x in 0..width {
            let index = y * width + x;
            if mask[index] {
                continue;
            }
            let distance = outside[index];
            if distance > grow + 1.0 {
                continue;
            }
            let alpha = if distance <= grow { 255.0 } else { (1.0 - (distance - grow)) * 255.0 };
            image.put_pixel(
                x as u32,
                y as u32,
                image::Rgba([outline.0, outline.1, outline.2, alpha.clamp(0.0, 255.0) as u8]),
            );
        }
    }
}

/// 线框：主体半透明，只留描边
pub fn wire(image: &mut RgbaImage, outline: (u8, u8, u8), strength: f32) {
    let width = image.width() as usize;
    let height = image.height() as usize;
    let mask = mask_of(image);
    let inner = distance_to(&mask, width, height, true);
    let body = dominant_color(image);
    let keep: f32 = 3.0; // 判定主要按颜色，距离只用来兜底
    let body_alpha = (255.0 * (1.0 - 0.5 * strength.clamp(0.0, 1.4))).clamp(60.0, 255.0) as u8;
    for y in 0..height {
        for x in 0..width {
            let index = y * width + x;
            if !mask[index] {
                continue;
            }
            let pixel = image.get_pixel(x as u32, y as u32).0;
            // 离描边色更近 → 认为是描边，保原样；否则把主体压成半透明
            let to_outline = color_distance(pixel, outline);
            let to_body = color_distance(pixel, body);
            if to_outline < to_body && inner[index] <= keep {
                // 描边：提成不透明，做出线框感
                image.put_pixel(x as u32, y as u32,
                                image::Rgba([pixel[0], pixel[1], pixel[2], 255]));
                continue;
            }
            image.put_pixel(
                x as u32,
                y as u32,
                image::Rgba([pixel[0], pixel[1], pixel[2], body_alpha]),
            );
        }
    }
}
