use crate::core::{self, Paths};
use anyhow::{anyhow, Context, Result};
use image::{DynamicImage, Rgba, RgbaImage};
use plist::Value;
use serde_json::json;
use std::fs;
use std::io::Cursor;

const PALETTE: &[(&str, &str, &str)] = &[
    ("樱花粉", "sakura", "#FF9AC5"),
    ("蜜桃粉", "peach-pink", "#FFB3C1"),
    ("豆沙粉", "bean-pink", "#D8A7B1"),
    ("玫瑰", "rose", "#E78FB3"),
    ("珊瑚橙", "coral", "#FFB38A"),
    ("杏色", "apricot", "#FFD3B6"),
    ("奶黄", "custard", "#FFE08A"),
    ("奶油", "cream", "#FFF1B8"),
    ("焦糖", "caramel", "#E6B88A"),
    ("奶茶", "milk-tea", "#D8B8A0"),
    ("青柠", "lime", "#D9F99D"),
    ("抹茶", "matcha", "#C5E1A5"),
    ("薄荷绿", "mint", "#A8E6CF"),
    ("鼠尾草", "sage", "#B7CDA7"),
    ("翡翠", "jade", "#6FD6A8"),
    ("青瓷", "celadon", "#A8DADC"),
    ("冰蓝", "ice-blue", "#BDE0FE"),
    ("雾蓝", "mist-blue", "#8ECAE6"),
    ("天空蓝", "sky-blue", "#90CDF4"),
    ("湖蓝", "lake-blue", "#6EC6E8"),
    ("石板蓝", "slate-blue", "#9FB3C8"),
    ("香芋紫", "taro", "#CDB4DB"),
    ("薰衣草", "lavender", "#D0C4F0"),
    ("葡萄紫", "grape", "#B79CED"),
    ("朱砂", "vermilion", "#E76F51"),
    ("番茄", "tomato", "#F94144"),
    ("珊瑚红", "coral-red", "#F25F5C"),
    ("蜜橙", "honey-orange", "#F4A261"),
    ("琥珀", "amber", "#F6BD60"),
    ("向日葵", "sunflower", "#F9C74F"),
    ("香槟", "champagne", "#F7E1B5"),
    ("可可", "cocoa", "#A9746E"),
    ("橄榄", "olive", "#A3B18A"),
    ("开心果", "pistachio", "#B7E4C7"),
    ("孔雀绿", "peacock", "#2A9D8F"),
    ("森绿", "forest", "#52796F"),
    ("海盐", "sea-salt", "#A2D2FF"),
    ("冰川", "glacier", "#CAF0F8"),
    ("牛仔蓝", "denim", "#457B9D"),
    ("午夜蓝", "midnight", "#1D3557"),
    ("宝石蓝", "sapphire", "#3A86FF"),
    ("天青", "azure", "#A9D6E5"),
    ("藕粉", "lotus", "#E8C4C4"),
    ("玫瑰灰", "rose-gray", "#B08BBB"),
    ("紫罗兰", "violet", "#9D4EDD"),
    ("梅子", "plum", "#7B2CBF"),
    ("紫藤", "wisteria", "#B8A1D9"),
    ("雾紫", "mauve", "#C8A2C8"),
];

pub fn hex_rgb(value: &str) -> (f64, f64, f64) {
    let value = value.trim_start_matches('#');
    let parse = |start: usize| u8::from_str_radix(&value[start..start + 2], 16).unwrap_or(0) as f64;
    (parse(0), parse(2), parse(4))
}

pub fn to_hex(red: f64, green: f64, blue: f64) -> String {
    format!(
        "#{:02X}{:02X}{:02X}",
        red.round().clamp(0.0, 255.0) as u8,
        green.round().clamp(0.0, 255.0) as u8,
        blue.round().clamp(0.0, 255.0) as u8
    )
}

pub fn rgb_to_hsv(red: f64, green: f64, blue: f64) -> (f64, f64, f64) {
    let max = red.max(green).max(blue);
    let min = red.min(green).min(blue);
    let delta = max - min;
    let hue = if delta == 0.0 {
        0.0
    } else if max == red {
        ((green - blue) / delta).rem_euclid(6.0) / 6.0
    } else if max == green {
        ((blue - red) / delta + 2.0) / 6.0
    } else {
        ((red - green) / delta + 4.0) / 6.0
    };
    let saturation = if max == 0.0 { 0.0 } else { delta / max };
    (hue, saturation, max)
}

pub fn hsv_to_rgb(hue: f64, saturation: f64, value: f64) -> (f64, f64, f64) {
    let i = (hue * 6.0).floor();
    let f = hue * 6.0 - i;
    let p = value * (1.0 - saturation);
    let q = value * (1.0 - f * saturation);
    let t = value * (1.0 - (1.0 - f) * saturation);
    match (i as i64).rem_euclid(6) {
        0 => (value, t, p),
        1 => (q, value, p),
        2 => (p, value, t),
        3 => (p, q, value),
        4 => (t, p, value),
        _ => (value, p, q),
    }
}

pub fn deepen(value: &str) -> String {
    let (red, green, blue) = hex_rgb(value);
    let (hue, saturation, brightness) = rgb_to_hsv(red / 255.0, green / 255.0, blue / 255.0);
    if saturation < 0.12 {
        return value.to_string();
    }
    let (red, green, blue) = hsv_to_rgb(hue, saturation.max(0.55), brightness.min(0.92));
    to_hex(red * 255.0, green * 255.0, blue * 255.0)
}

fn tint_image(image: &RgbaImage, fill: (f64, f64, f64), outline: (f64, f64, f64), anim: (f64, f64, f64), keep_red: bool) -> RgbaImage {
    let mut output = RgbaImage::new(image.width(), image.height());
    for (x, y, pixel) in image.enumerate_pixels() {
        let [red, green, blue, alpha] = pixel.0;
        if alpha == 0 {
            output.put_pixel(x, y, Rgba([0, 0, 0, 0]));
            continue;
        }
        let (rf, gf, bf) = (red as f64, green as f64, blue as f64);
        let max = rf.max(gf).max(bf);
        let min = rf.min(gf).min(bf);
        let saturation = if max == 0.0 { 0.0 } else { (max - min) / max };
        let value = if keep_red || saturation > 0.12 {
            if keep_red {
                [red, green, blue, alpha]
            } else {
                [anim.0.round() as u8, anim.1.round() as u8, anim.2.round() as u8, alpha]
            }
        } else {
            let t = (0.2126 * rf + 0.7152 * gf + 0.0722 * bf) / 255.0;
            [
                (outline.0 + (fill.0 - outline.0) * t).round() as u8,
                (outline.1 + (fill.1 - outline.1) * t).round() as u8,
                (outline.2 + (fill.2 - outline.2) * t).round() as u8,
                alpha,
            ]
        };
        output.put_pixel(x, y, Rgba(value));
    }
    output
}

fn encode_png(image: &RgbaImage) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    DynamicImage::ImageRgba8(image.clone())
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .context("编码 PNG 失败")?;
    Ok(bytes)
}

fn read_config(name: &str) -> Option<String> {
    let home = std::env::var("HOME").unwrap_or_default();
    std::fs::read_to_string(
        std::path::Path::new(&home)
            .join("Library/Application Support/Mousecape")
            .join(name),
    )
    .ok()
    .map(|text| text.trim().to_string())
}

/// 质感风格：flat / bevel / metal（默认 metal）
pub fn style_name() -> String {
    read_config("cursor-style").unwrap_or_else(|| "metal".to_string())
}

/// 质感强度：优先级 环境变量 W11CURSOR_BEVEL > 配置文件 cursor-style-strength > 1.0
pub fn style_strength() -> f32 {
    if let Ok(value) = std::env::var("W11CURSOR_BEVEL") {
        if let Ok(number) = value.trim().parse::<f32>() {
            return number;
        }
    }
    read_config("cursor-style-strength")
        .and_then(|text| text.parse::<f32>().ok())
        .unwrap_or(1.0)
}

/// 立体感强度：优先级 环境变量 W11CURSOR_BEVEL > 配置文件 bevel-strength > 1.0
pub fn bevel_strength() -> f32 {
    if let Ok(value) = std::env::var("W11CURSOR_BEVEL") {
        if let Ok(number) = value.trim().parse::<f32>() {
            return number;
        }
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let file = std::path::Path::new(&home)
        .join("Library/Application Support/Mousecape/bevel-strength");
    std::fs::read_to_string(file)
        .ok()
        .and_then(|text| text.trim().parse::<f32>().ok())
        .unwrap_or(1.0)
}

pub fn tint_cape(base: &Value, identifier: &str, name: &str, fill: &str, outline: &str, anim: &str) -> Result<Value> {
    let mut cape = base.clone();
    let dict = cape
        .as_dictionary_mut()
        .ok_or_else(|| anyhow!("cape 不是字典"))?;
    dict.insert("Identifier".to_string(), Value::String(identifier.to_string()));
    dict.insert("CapeName".to_string(), Value::String(name.to_string()));

    let fill = hex_rgb(fill);
    let outline = hex_rgb(outline);
    let anim = hex_rgb(anim);
    let red_keys = ["com.apple.cursor.3", "com.apple.cursor.25"];
    let outline_rgb = (outline.0 as u8, outline.1 as u8, outline.2 as u8);

    let cursors = dict
        .get_mut("Cursors")
        .and_then(|value| value.as_dictionary_mut())
        .ok_or_else(|| anyhow!("cape 缺少 Cursors"))?;
    for (key, cursor) in cursors.iter_mut() {
        let keep_red = red_keys.contains(&key.as_str());
        let cursor_dict = cursor
            .as_dictionary_mut()
            .ok_or_else(|| anyhow!("cursor 不是字典: {key}"))?;
        let reps = cursor_dict
            .get_mut("Representations")
            .and_then(|value| value.as_array_mut())
            .ok_or_else(|| anyhow!("cursor 缺少 Representations: {key}"))?;
        for rep in reps {
            if let Value::Data(png) = rep {
                let image = image::load_from_memory(png)
                    .with_context(|| format!("解码 cursor PNG 失败: {key}"))?
                    .to_rgba8();
                let mut tinted = tint_image(&image, fill, outline, anim, keep_red);
                // 质感处理：metal=金属光泽，bevel=立体光影，flat=扁平
                let rim = ((tinted.width() as f32) / 40.0).max(1.0);
                let strength = style_strength();
                match style_name().as_str() {
                    "metal" => crate::metal::apply(&mut tinted, rim, strength),
                    "bevel" => crate::bevel::apply(&mut tinted, rim, strength),
                    "crisp" => crate::crisp::apply(&mut tinted, strength),
                    "glow" => crate::fx::glow(&mut tinted, strength),
                    "shadow" => crate::fx::shadow(&mut tinted, rim, strength),
                    "bold" => crate::fx::bold(&mut tinted, outline_rgb, rim, strength),
                    "wire" => crate::fx::wire(&mut tinted, outline_rgb, strength),
                    _ => {}
                }
                *rep = Value::Data(encode_png(&tinted)?);
            }
        }
    }
    Ok(cape)
}

pub fn build(paths: &Paths) -> Result<()> {
    fs::create_dir_all(&paths.rotate_dir)?;
    let light = Value::from_file(paths.light_cape())?;
    let dark = Value::from_file(paths.dark_cape())?;
    let mut entries = Vec::new();

    for (name, slug, hex) in PALETTE {
        let anim = deepen(hex);
        let light_path = paths.rotate_cape(slug, "light");
        let dark_path = paths.rotate_cape(slug, "dark");
        let light_cape = tint_cape(
            &light,
            &format!("local.w11cursor.rotate.{slug}.light"),
            &format!("Win11 概念版 · {name}（黑边）"),
            hex,
            "#000000",
            &anim,
        )?;
        let dark_cape = tint_cape(
            &dark,
            &format!("local.w11cursor.rotate.{slug}.dark"),
            &format!("Win11 概念版 · {name}（白边）"),
            "#FFFFFF",
            hex,
            &anim,
        )?;
        light_cape.to_file_xml(&light_path)?;
        dark_cape.to_file_xml(&dark_path)?;
        entries.push(json!({
            "name": name,
            "slug": slug,
            "hex": hex,
            "anim": anim,
            "light": light_path,
            "dark": dark_path,
            "bytes_light": fs::metadata(&light_path)?.len(),
            "bytes_dark": fs::metadata(&dark_path)?.len(),
        }));
        println!("{name}\t{hex}\tanim={anim}");
    }

    let file = fs::File::create(&paths.palette)?;
    serde_json::to_writer_pretty(file, &entries)?;
    println!("PALETTE: {}", paths.palette.display());
    println!("TOTAL CAPES: {}", entries.len() * 2);
    core::generate_previews(paths)?;
    Ok(())
}
