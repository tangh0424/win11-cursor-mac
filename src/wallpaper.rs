//! 跟随桌面壁纸主色生成光标配色。
//!
//! 流程：找到当前壁纸文件 → 用 sips 转一张小图（壁纸常是 HEIC，image crate 不认）
//! → 取「高饱和像素」的加权平均色 → 收敛到适合当光标的色域 → 生成黑边/白边两套 cape。

use crate::core::{self, Paths};
use crate::palette;
use anyhow::{Context, Result};
use image::RgbaImage;
use plist::Value;
use std::path::{Path as StdPath, PathBuf};
use std::process::Command;

/// 在 plist 里递归找看起来像图片路径的字符串（壁纸配置结构各版本不一样，用启发式）
fn collect_image_strings(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(text) => {
            let lower = text.to_lowercase();
            if [".heic", ".jpg", ".jpeg", ".png", ".tiff", ".tif"]
                .iter()
                .any(|ext| lower.contains(ext))
            {
                out.push(text.clone());
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_image_strings(item, out);
            }
        }
        Value::Dictionary(dict) => {
            for (_, item) in dict {
                collect_image_strings(item, out);
            }
        }
        _ => {}
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(
                std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or(""),
                16,
            ) {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// 找当前壁纸文件路径
pub fn find_wallpaper(_paths: &Paths) -> Result<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_default();
    let plist_path = PathBuf::from(&home)
        .join("Library/Application Support/com.apple.wallpaper/Store/Index.plist");
    if !plist_path.exists() {
        anyhow::bail!(
            "没找到壁纸索引：{}\n（可以手动指定：w11cursor wallpaper /路径/图片.heic）",
            plist_path.display()
        );
    }
    let value = Value::from_file(&plist_path)
        .with_context(|| format!("解析失败：{}", plist_path.display()))?;
    let mut strings = Vec::new();
    collect_image_strings(&value, &mut strings);
    for raw in strings.iter().rev() {
        let trimmed = raw.strip_prefix("file://").unwrap_or(raw);
        let decoded = percent_decode(trimmed);
        let path = PathBuf::from(decoded.trim_end_matches('/'));
        if path.exists() {
            return Ok(path);
        }
    }
    // 动态航拍壁纸（aerial）：索引里只有 assetID，视频文件不一定在本机
    if let Some(asset) = aerial_asset_id(&value) {
        for candidate in aerial_candidates(&asset) {
            if candidate.exists() {
                return Ok(candidate);
            }
        }
        anyhow::bail!(
            "你现在用的是动态航拍壁纸（assetID {asset}），视频文件不在本机，取不到主色。\n\
             两个办法：\n\
             1) 临时换成一张静态图片壁纸，再跑一次 w11cursor wallpaper\n\
             2) 直接指定图片：w11cursor wallpaper /路径/图片.heic --apply"
        );
    }
    anyhow::bail!("壁纸索引里没找到可用图片，请手动指定：w11cursor wallpaper /路径/图片.jpg")
}

fn aerial_asset_id(value: &Value) -> Option<String> {
    fn walk(value: &Value, found: &mut Option<String>) {
        match value {
            Value::Data(bytes) => {
                if found.is_none() {
                    if let Ok(inner) = plist::Value::from_reader(std::io::Cursor::new(bytes.clone())) {
                        walk(&inner, found);
                    }
                }
            }
            Value::Dictionary(dict) => {
                if let Some(Value::String(asset)) = dict.get("assetID") {
                    *found = Some(asset.clone());
                    return;
                }
                for (_, item) in dict {
                    walk(item, found);
                }
            }
            Value::Array(items) => {
                for item in items {
                    walk(item, found);
                }
            }
            _ => {}
        }
    }
    let mut found = None;
    walk(value, &mut found);
    found
}

fn aerial_candidates(asset: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let roots = [
        "/Library/Application Support/com.apple.idleassetsd/Customer".to_string(),
        format!(
            "{}/Library/Application Support/com.apple.idleassetsd/Customer",
            std::env::var("HOME").unwrap_or_default()
        ),
    ];
    for root in roots {
        for ext in ["mov", "mp4"] {
            out.push(PathBuf::from(&root).join(format!("{asset}.{ext}")));
        }
        let base = PathBuf::from(&root);
        if let Ok(entries) = std::fs::read_dir(&base) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(|name| name.contains(asset))
                    .unwrap_or(false)
                {
                    out.push(path);
                }
            }
        }
    }
    out
}

fn load_small(image_path: &StdPath, tmp: &StdPath) -> Result<RgbaImage> {
    let status = Command::new("/usr/bin/sips")
        .args(["-s", "format", "png", "-Z", "160"])
        .arg(image_path)
        .arg("--out")
        .arg(tmp)
        .status()
        .context("调用 sips 失败")?;
    if !status.success() {
        anyhow::bail!("sips 转换壁纸失败：{}", image_path.display());
    }
    let image = image::open(tmp)
        .with_context(|| format!("读取转换结果失败：{}", tmp.display()))?
        .to_rgba8();
    Ok(image)
}

/// 取主色：偏爱饱和、不太暗的像素，按饱和度加权
pub fn dominant_color(image: &RgbaImage) -> (u8, u8, u8) {
    let mut weight_sum = 0.0f64;
    let (mut red_sum, mut green_sum, mut blue_sum) = (0.0f64, 0.0f64, 0.0f64);
    let step = (image.width() / 80).max(1);
    for y in (0..image.height()).step_by(step as usize) {
        for x in (0..image.width()).step_by(step as usize) {
            let pixel = image.get_pixel(x, y);
            let [r, g, b, a] = pixel.0;
            if a < 200 {
                continue;
            }
            let (rf, gf, bf) = (r as f64, g as f64, b as f64);
            let max = rf.max(gf).max(bf);
            let min = rf.min(gf).min(bf);
            if max < 24.0 || min > 235.0 {
                continue; // 太黑或太白
            }
            let saturation = if max == 0.0 { 0.0 } else { (max - min) / max };
            let weight = (saturation + 0.05).powi(2);
            weight_sum += weight;
            red_sum += rf * weight;
            green_sum += gf * weight;
            blue_sum += bf * weight;
        }
    }
    if weight_sum <= 0.0 {
        return (128, 128, 128);
    }
    (
        (red_sum / weight_sum).round() as u8,
        (green_sum / weight_sum).round() as u8,
        (blue_sum / weight_sum).round() as u8,
    )
}

/// 收敛到光标友好色域：保证有一定彩度、别太暗也别太荧光
fn pleasant(hex: &str) -> String {
    let (r, g, b) = palette::hex_rgb(hex);
    let (hue, saturation, value) = palette::rgb_to_hsv(r / 255.0, g / 255.0, b / 255.0);
    let saturation = saturation.max(0.42).min(0.62);
    let value = value.max(0.78).min(0.92);
    let (r, g, b) = palette::hsv_to_rgb(hue, saturation, value);
    palette::to_hex(r * 255.0, g * 255.0, b * 255.0)
}

pub fn run(paths: &Paths, explicit: Option<PathBuf>, apply: bool) -> Result<()> {
    let source = match explicit {
        Some(path) => path,
        None => find_wallpaper(paths)?,
    };
    println!("壁纸：{}", source.display());
    let tmp = std::env::temp_dir().join("w11cursor-wallpaper.png");
    let small = load_small(&source, &tmp)?;
    let (r, g, b) = dominant_color(&small);
    let raw_hex = format!("#{r:02X}{g:02X}{b:02X}");
    let hex = pleasant(&raw_hex);
    println!("主色：{raw_hex} → 光标色：{hex}");

    let light_base = Value::from_file(paths.light_cape())?;
    let dark_base = Value::from_file(paths.dark_cape())?;
    let anim = palette::deepen(&hex);
    let light = palette::tint_cape(
        &light_base,
        "local.w11cursor.wallpaper.light",
        &format!("壁纸主色 · {hex}（黑边）"),
        &hex,
        "#000000",
        &anim,
    )?;
    let dark = palette::tint_cape(
        &dark_base,
        "local.w11cursor.wallpaper.dark",
        &format!("壁纸主色 · {hex}（白边）"),
        &hex,
        "#FFFFFF",
        &anim,
    )?;
    std::fs::create_dir_all(&paths.rotate_dir)?;
    let light_path = paths.rotate_cape("wallpaper", "light");
    let dark_path = paths.rotate_cape("wallpaper", "dark");
    light.to_file_xml(&light_path)?;
    dark.to_file_xml(&dark_path)?;
    println!("已生成：{}", light_path.display());
    println!("已生成：{}", dark_path.display());

    if apply {
        let chosen = if core::random_appearance() == "light" {
            &light_path
        } else {
            &dark_path
        };
        core::apply_cape(chosen)?;
        println!("已应用：{}", chosen.display());
    } else {
        println!("想直接应用：w11cursor apply wallpaper（或加 --apply）");
    }
    Ok(())
}

/// 给 `apply wallpaper` 用：确保壁纸 cape 存在，否则先生成
pub fn ensure_capes(paths: &Paths) -> Result<()> {
    let light = paths.rotate_cape("wallpaper", "light");
    if !light.exists() {
        run(paths, None, false)?;
    }
    Ok(())
}

pub fn wallpaper_cape(paths: &Paths, appearance: &str) -> PathBuf {
    paths.rotate_cape("wallpaper", appearance)
}
