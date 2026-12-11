//! 给光标位图加立体感。
//!
//! 原素材是扁平的单色块 + 细描边。这里在染色之后补三件事：
//!   1. 内外距离场（chamfer 距离变换）→ 得到每个像素到边缘的距离，用它算"法线"
//!   2. 定向光照：光从左上来，朝左/朝上的边变亮、朝右/朝下的边变暗
//!   3. 边缘高光 + 落影：左上棱线加一道高光，整体下方投一层柔和阴影
//!
//! 只在"主体"像素上做，最外圈描边保持原色（黑边/白边的身份不能丢）。

/// 到最近透明像素的距离（只在 mask 内部有意义）
fn distance_field(mask: &[bool], width: usize, height: usize) -> Vec<f32> {
    const FAR: f32 = 1.0e6;
    let mut dist = vec![FAR; width * height];
    for index in 0..width * height {
        if !mask[index] {
            dist[index] = 0.0;
        }
    }
    let at = |x: usize, y: usize| y * width + x;
    // 正向扫描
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
    // 反向扫描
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

fn box_blur(input: &[f32], width: usize, height: usize, radius: usize) -> Vec<f32> {
    let mut temp = vec![0.0f32; input.len()];
    let mut out = vec![0.0f32; input.len()];
    for y in 0..height {
        for x in 0..width {
            let mut sum = 0.0f32;
            let mut count = 0.0f32;
            for dx in -(radius as isize)..=(radius as isize) {
                let nx = x as isize + dx;
                if nx < 0 || nx >= width as isize {
                    continue;
                }
                sum += input[y * width + nx as usize];
                count += 1.0;
            }
            temp[y * width + x] = sum / count.max(1.0);
        }
    }
    for y in 0..height {
        for x in 0..width {
            let mut sum = 0.0f32;
            let mut count = 0.0f32;
            for dy in -(radius as isize)..=(radius as isize) {
                let ny = y as isize + dy;
                if ny < 0 || ny >= height as isize {
                    continue;
                }
                sum += temp[ny as usize * width + x];
                count += 1.0;
            }
            out[y * width + x] = sum / count.max(1.0);
        }
    }
    out
}

/// 给一张已经染好色的光标图加光影。`rim` 是描边厚度（像素），`strength` 0~1.5。
pub fn apply(image: &mut image::RgbaImage, rim: f32, strength: f32) {
    if strength <= 0.0 {
        return;
    }
    let width = image.width() as usize;
    let height = image.height() as usize;
    if width < 3 || height < 3 {
        return;
    }
    let mask: Vec<bool> = image.pixels().map(|pixel| pixel.0[3] > 8).collect();
    if !mask.iter().any(|&value| value) {
        return;
    }
    let dist = distance_field(&mask, width, height);

    // 落影：整体向右下偏移一点点，模糊一层很淡的黑
    let offset = ((width as f32) / 48.0).round().max(1.0) as isize;
    let mut shadow_alpha = vec![0.0f32; width * height];
    for y in 0..height {
        for x in 0..width {
            if !mask[y * width + x] {
                continue;
            }
            let nx = x as isize + offset;
            let ny = y as isize + offset * 2;
            if nx < 0 || ny < 0 || nx >= width as isize || ny >= height as isize {
                continue;
            }
            shadow_alpha[ny as usize * width + nx as usize] = 1.0;
        }
    }
    shadow_alpha = box_blur(&shadow_alpha, width, height, offset as usize + 1);

    // 光照方向：从左上来（屏幕坐标 y 向下）
    let light = (0.52f32, 0.85f32);

    let mut shaded = image.clone();
    for y in 0..height {
        for x in 0..width {
            let index = y * width + x;
            let pixel = image.get_pixel(x as u32, y as u32).0;
            let alpha = pixel[3];
            if alpha == 0 {
                continue;
            }
            let d = dist[index];
            if d <= rim {
                continue; // 最外圈描边保持原样
            }
            // 法线 = 距离场梯度（指向内部），再归一化
            let left = if x > 0 { dist[index - 1] } else { d };
            let right = if x + 1 < width { dist[index + 1] } else { d };
            let up = if y > 0 { dist[index - width] } else { d };
            let down = if y + 1 < height { dist[index + width] } else { d };
            let gx = right - left;
            let gy = down - up;
            let len = (gx * gx + gy * gy).sqrt();
            let (nx, ny) = if len > 1e-4 {
                (gx / len, gy / len)
            } else {
                (0.0, 0.0)
            };
            let lambert = (nx * light.0 + ny * light.1).clamp(-1.0, 1.0);
            let lit = ((lambert + 1.0) * 0.5).clamp(0.0, 1.0);

            // 基础定向光 + 越靠边越明显（内部趋于平）
            let edge_fade = (1.0 - (d / (rim * 3.0 + 6.0))).clamp(0.0, 1.0);
            let shade = 1.0 + (lit - 0.5) * 0.95 * edge_fade * strength;
            // 靠近描边的内侧压暗一点，做出"倒角"的感觉
            let rim_shade = 1.0 - 0.16 * strength * (1.0 - ((d - rim) / (rim + 2.0)).clamp(0.0, 1.0));

            let mut color = [0f32; 3];
            for channel in 0..3 {
                color[channel] = pixel[channel] as f32 * shade * rim_shade;
            }
            // 左上棱线加一道高光
            let specular = (lit - 0.62).max(0.0) / 0.38 * edge_fade * strength;
            if specular > 0.0 {
                for channel in 0..3 {
                    color[channel] += (255.0 - color[channel]) * specular * 0.55;
                }
            }
            shaded.put_pixel(
                x as u32,
                y as u32,
                image::Rgba([
                    color[0].clamp(0.0, 255.0) as u8,
                    color[1].clamp(0.0, 255.0) as u8,
                    color[2].clamp(0.0, 255.0) as u8,
                    alpha,
                ]),
            );
        }
    }

    // 把落影合到原图下面
    for y in 0..height {
        for x in 0..width {
            let index = y * width + x;
            let sa = shadow_alpha[index];
            if sa <= 0.01 {
                continue;
            }
            let base = shaded.get_pixel(x as u32, y as u32).0;
            let shadow_a = (sa * 90.0 * strength).clamp(0.0, 255.0) as f32 / 255.0;
            let under = 1.0 - shadow_a;
            shaded.put_pixel(
                x as u32,
                y as u32,
                image::Rgba([
                    (base[0] as f32 * under) as u8,
                    (base[1] as f32 * under) as u8,
                    (base[2] as f32 * under) as u8,
                    ((base[3] as f32 / 255.0 + shadow_a * (1.0 - base[3] as f32 / 255.0)) * 255.0)
                        .clamp(0.0, 255.0) as u8,
                ]),
            );
        }
    }

    *image = shaded;
}
