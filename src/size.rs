//! 光标大小三档切换。
//!
//! 原理：cape 里的 `PointsWide/PointsHigh` 决定逻辑尺寸，`Representations` 是 1x/2x 位图。
//! 所以缩放要同时改这两边，热点也得按同比例缩放，否则点击位置会整体偏移。

use crate::core::Paths;
use anyhow::{anyhow, Context, Result};
use plist::Value;
use std::io::Cursor;

/// 三档：小 = 32pt（系统原尺寸）、中 = 40pt（默认）、大 = 48pt
pub fn preset(code: &str) -> Result<u32> {
    match code.to_lowercase().as_str() {
        "s" | "small" | "小" => Ok(32),
        "m" | "medium" | "中" => Ok(40),
        "l" | "large" | "大" => Ok(48),
        other => Err(anyhow!("未知档位：{other}（可用 s / m / l）")),
    }
}

fn current_points(cape: &Value) -> f64 {
    cape.as_dictionary()
        .and_then(|dict| dict.get("Cursors"))
        .and_then(|value| value.as_dictionary())
        .and_then(|cursors| cursors.get("com.apple.coregraphics.Arrow"))
        .and_then(|arrow| arrow.as_dictionary())
        .and_then(|arrow| arrow.get("PointsWide"))
        .and_then(|value| value.as_real())
        .unwrap_or(32.0)
}

fn scale_cape(cape: &mut Value, factor: f64) -> Result<()> {
    let cursors = cape
        .as_dictionary_mut()
        .and_then(|dict| dict.get_mut("Cursors"))
        .and_then(|value| value.as_dictionary_mut())
        .ok_or_else(|| anyhow!("cape 缺少 Cursors"))?;
    for (key, cursor) in cursors.iter_mut() {
        let cursor = cursor
            .as_dictionary_mut()
            .ok_or_else(|| anyhow!("cursor 不是字典：{key}"))?;
        for field in ["PointsWide", "PointsHigh", "HotSpotX", "HotSpotY"] {
            if let Some(value) = cursor.get_mut(field) {
                if let Some(number) = value.as_real() {
                    *value = Value::Real(number * factor);
                }
            }
        }
        if let Some(Value::Array(reps)) = cursor.get_mut("Representations") {
            for rep in reps.iter_mut() {
                if let Value::Data(bytes) = rep {
                    let image = image::load_from_memory(bytes)
                        .with_context(|| format!("解码 PNG 失败：{key}"))?
                        .to_rgba8();
                    let width = ((image.width() as f64) * factor).round().max(1.0) as u32;
                    let height = ((image.height() as f64) * factor).round().max(1.0) as u32;
                    let resized = image::imageops::resize(
                        &image,
                        width,
                        height,
                        image::imageops::FilterType::Lanczos3,
                    );
                    let mut buffer = Vec::new();
                    image::DynamicImage::ImageRgba8(resized)
                        .write_to(&mut Cursor::new(&mut buffer), image::ImageFormat::Png)
                        .with_context(|| format!("编码 PNG 失败：{key}"))?;
                    *rep = Value::Data(buffer);
                }
            }
        }
    }
    Ok(())
}

/// 把基础 cape 缩放到目标点数，并写回规范位置（palette 会从这里重新染色）
pub fn apply(paths: &Paths, target_points: u32) -> Result<()> {
    for (appearance, canonical) in [
        ("light", paths.light_cape()),
        ("dark", paths.dark_cape()),
    ] {
        // 32pt 原始基准：优先用安装脚本留的 orig32，其次用当前文件
        let base_32 = paths
            .base
            .join(format!("capes/local.w11concept.{appearance}.orig32.cape"));
        let source = if base_32.exists() {
            base_32
        } else {
            canonical.clone()
        };
        let mut cape = Value::from_file(&source)
            .with_context(|| format!("读取失败：{}", source.display()))?;
        let current = current_points(&cape);
        if current <= 0.0 {
            anyhow::bail!("{} 里的 PointsWide 不合法", source.display());
        }
        let factor = target_points as f64 / current;
        scale_cape(&mut cape, factor)?;
        if let Some(dict) = cape.as_dictionary_mut() {
            dict.insert(
                "CapeName".to_string(),
                Value::String(format!("Win11 概念版 · 基础（{target_points}pt）")),
            );
        }
        cape.to_file_xml(&canonical)?;
        println!(
            "{} → {}pt（原 {}pt，×{:.2}）",
            canonical.file_name().unwrap_or_default().to_string_lossy(),
            target_points,
            current,
            factor
        );
    }
    Ok(())
}
