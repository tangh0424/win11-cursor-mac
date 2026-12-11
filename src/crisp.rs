//! "crisp" 风格：不改颜色、不加渐变，只做两件系统光标真正会做的事——
//! 1. 反锐化掩模（unsharp mask）：把 32px 素材放大后的软边收紧，边缘变利落
//! 2. 硬投影：向右下偏移 1px 的实心半透明黑影（不模糊），让光标在浅色背景上"浮"起来
//!
//! 这两步不会把画面弄脏，因为不做内部渐变；立体感来自轮廓对比，不是材质滤镜。

use image::RgbaImage;

fn box_blur_channel(input: &[f32], width: usize, height: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; input.len()];
    for y in 0..height {
        for x in 0..width {
            let mut sum = 0.0;
            let mut count = 0.0;
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let ny = y as i32 + dy;
                    let nx = x as i32 + dx;
                    if ny < 0 || nx < 0 || ny >= height as i32 || nx >= width as i32 {
                        continue;
                    }
                    sum += input[ny as usize * width + nx as usize];
                    count += 1.0;
                }
            }
            out[y * width + x] = sum / count;
        }
    }
    out
}

pub fn apply(image: &mut RgbaImage, amount: f32) {
    let width = image.width() as usize;
    let height = image.height() as usize;
    if width < 3 || height < 3 || amount <= 0.0 {
        return;
    }

    // ---- 1) 硬投影（在下面垫一层偏移的黑影）----
    let offset = ((width as f32) / 48.0).round().max(1.0) as i64;
    let source = image.clone();
    let mut shadowed = source.clone();
    for y in 0..height {
        for x in 0..width {
            let pixel = source.get_pixel(x as u32, y as u32).0;
            if pixel[3] == 0 {
                continue;
            }
            let nx = x as i64 + offset;
            let ny = y as i64 + offset;
            if nx < 0 || ny < 0 || nx >= width as i64 || ny >= height as i64 {
                continue;
            }
            let target = shadowed.get_pixel_mut(nx as u32, ny as u32);
            let shadow_strength = (pixel[3] as f32 / 255.0) * 0.38;
            if target.0[3] as f32 / 255.0 < shadow_strength {
                target.0 = [0, 0, 0, (shadow_strength * 255.0) as u8];
            }
        }
    }
    // 把原图叠回影子上面
    for y in 0..height {
        for x in 0..width {
            let pixel = source.get_pixel(x as u32, y as u32).0;
            if pixel[3] == 0 {
                continue;
            }
            let target = shadowed.get_pixel_mut(x as u32, y as u32);
            let a = pixel[3] as f32 / 255.0;
            let under = 1.0 - a;
            target.0 = [
                (pixel[0] as f32 * a + target.0[0] as f32 * under) as u8,
                (pixel[1] as f32 * a + target.0[1] as f32 * under) as u8,
                (pixel[2] as f32 * a + target.0[2] as f32 * under) as u8,
                ((a + target.0[3] as f32 / 255.0 * under) * 255.0).clamp(0.0, 255.0) as u8,
            ];
        }
    }

    // ---- 2) 反锐化：只在"实心"像素上做，避免半透明边缘乱掉 ----
    let luminance: Vec<f32> = shadowed
        .pixels()
        .map(|pixel| {
            let [r, g, b, a] = pixel.0;
            if a < 250 {
                0.0
            } else {
                0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32
            }
        })
        .collect();
    let blurred = box_blur_channel(&luminance, width, height);
    let mut sharpened = shadowed.clone();
    for y in 0..height {
        for x in 0..width {
            let index = y * width + x;
            let pixel = shadowed.get_pixel(x as u32, y as u32).0;
            if pixel[3] < 250 {
                continue;
            }
            let detail = luminance[index] - blurred[index];
            if detail.abs() < 1.0 {
                continue;
            }
            let boost = detail * amount * 1.6;
            let value = [
                pixel[0] as f32 + boost,
                pixel[1] as f32 + boost,
                pixel[2] as f32 + boost,
            ];
            sharpened.put_pixel(
                x as u32,
                y as u32,
                image::Rgba([
                    value[0].clamp(0.0, 255.0) as u8,
                    value[1].clamp(0.0, 255.0) as u8,
                    value[2].clamp(0.0, 255.0) as u8,
                    pixel[3],
                ]),
            );
        }
    }

    *image = sharpened;
}
