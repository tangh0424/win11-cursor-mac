mod bevel;
mod crisp;
mod fx;
mod core;
mod hotkey;
mod menu;
mod metal;
mod palette;
mod size;
mod wallpaper;

use anyhow::Result;
use clap::{Parser, Subcommand};
use core::Paths;

#[derive(Parser)]
#[command(name = "w11cursor", version, about = "Win11 概念版光标工具（Rust）")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// 运行菜单栏 App
    Menu,
    /// 应用颜色：slug / white / dark / pink / pink-dark / off
    Apply { color: String },
    /// 自动轮换
    Rotate {
        #[command(subcommand)]
        action: RotateAction,
    },
    /// 从 cape 重新生成 48 色光标预览
    Previews,
    /// 从基础 cape 重新生成 48 色（96 个明暗 cape）并写 palette.json
    Palette,
    /// 查看当前轮换状态
    Status,
    /// 切换光标大小：s(32pt) / m(40pt) / l(48pt)
    Size { level: String },
    /// 调整立体感强度（0=扁平，1=默认，1.5=很强），会重新生成 48 个 cape
    Bevel { strength: f32 },
    /// 点击涟漪：on / off / status / test
    Ripple {
        #[command(subcommand)]
        action: RippleAction,
    },
    /// 切换质感：flat(扁平) / metal(金属光泽) / bevel(立体光影)，可带强度
    Style {
        kind: String,
        strength: Option<f32>,
    },
    /// 用当前桌面壁纸的主色生成一套光标
    Wallpaper {
        /// 直接指定图片路径（不给就自动读系统壁纸）
        path: Option<String>,
        /// 生成后立即应用
        #[arg(long)]
        apply: bool,
    },
    /// 按前台 App 自动换色：on / off / list / edit
    Appwatch {
        #[command(subcommand)]
        action: AppwatchAction,
    },
}

#[derive(Subcommand)]
enum RotateAction {
    Start,
    Stop,
    Status,
    Next,
    Run,
    Resume,
    Goto { index: usize },
    List,
    Interval { seconds: i64 },
}

#[derive(Subcommand)]
enum RippleAction {
    On,
    Off,
    Status,
    /// 在鼠标当前位置放一次当前特效
    Test,
    /// 选择特效：w11cursor ripple fx <名字|random>
    Fx { name: String },
    /// 列出所有特效
    List,
    /// 连击聚合开关：on / off
    Combo { state: String },
}

const EFFECTS: &[(&str, &str)] = &[
    ("ripple", "水面涟漪：3 圈错开扩散"),
    ("sonar", "声呐脉冲：5 道细环快速扩散"),
    ("impact", "砸地面：冲击波 + 中心闪光 + 地面裂纹 + 碎块飞散"),
    ("blast", "爆炸：火球 + 烟圈 + 火星四溅"),
    ("lightning", "闪电：抖动折线 + 分叉 + 辉光闪烁"),
    ("sparks", "火花：十几颗亮点向外飞散"),
    ("confetti", "彩纸屑：彩色纸片旋转飘落"),
    ("petals", "花瓣飘散：花瓣形色块旋转飘落"),
    ("ink", "墨点溅开：不规则墨斑扩散 + 甩出小墨点"),
    ("stars", "星芒：四角星 + 周围小星星"),
    ("web", "蛛网：放射丝 + 同心网线"),
    ("pixel", "像素化：方块像素向外散开"),
    ("gravity", "引力内收：粒子向中心收拢后爆闪"),
    ("rainbow", "彩虹环：多色同心环依次扩散"),
    ("random", "随机：每次点击随机抽一个"),
];

#[derive(Subcommand)]
enum AppwatchAction {
    On,
    Off,
    List,
    /// 打开规则文件（app-colors.json）编辑
    Edit,
    /// 自检：打印当前前台 App 和它会用的颜色
    Test,
    Path,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let paths = Paths::new();
    core::warm_cursor_target_cache();

    match cli.command {
        Commands::Menu => menu::run(paths),
        Commands::Apply { color } => core::apply_named(&paths, &color),
        Commands::Previews => {
            core::generate_previews(&paths)?;
            Ok(())
        }
        Commands::Palette => palette::build(&paths),
        Commands::Status => core::rotate_status(&paths),
        Commands::Size { level } => {
            let points = size::preset(&level)?;
            size::apply(&paths, points)?;
            palette::build(&paths)?;
            core::rotate_resume(&paths)?;
            println!("已切到 {points}pt 并重新生成 48 个 cape");
            Ok(())
        }
        Commands::Ripple { action } => {
            let app = std::env::var("HOME")
                .map(std::path::PathBuf::from)
                .unwrap_or_default()
                .join("Applications/ClickRipple.app");
            let binary = app.join("Contents/MacOS/ClickRipple");
            let plist = std::env::var("HOME")
                .map(std::path::PathBuf::from)
                .unwrap_or_default()
                .join("Library/LaunchAgents/local.w11cursor.ripple.plist");
            let label = "local.w11cursor.ripple";
            let running = || {
                std::process::Command::new("pgrep")
                    .args(["-f", "ClickRipple"])
                    .output()
                    .map(|out| out.status.success())
                    .unwrap_or(false)
            };
            match action {
                RippleAction::On => {
                    if !binary.exists() {
                        anyhow::bail!("没找到 {}，先装 app bundle", binary.display());
                    }
                    if !plist.exists() {
                        let content = format!(
                            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>Label</key><string>{label}</string>\n<key>ProgramArguments</key><array><string>{}</string></array>\n<key>RunAtLoad</key><true/>\n<key>KeepAlive</key><false/>\n<key>StandardOutPath</key><string>{}/Library/Logs/w11cursor-ripple.log</string>\n<key>StandardErrorPath</key><string>{}/Library/Logs/w11cursor-ripple.log</string>\n</dict></plist>\n",
                            binary.display(),
                            std::env::var("HOME").unwrap_or_default(),
                            std::env::var("HOME").unwrap_or_default()
                        );
                        std::fs::write(&plist, content)?;
                    }
                    let _ = std::process::Command::new("launchctl")
                        .args(["unload", &plist.to_string_lossy()])
                        .output();
                    std::process::Command::new("launchctl")
                        .args(["load", "-w", &plist.to_string_lossy()])
                        .output()?;
                    println!("点击涟漪：已开启（登录后自动启动）");
                    println!("快捷键 ⌃⌥R 可手动放一个涟漪；想验证跑 w11cursor ripple test");
                    Ok(())
                }
                RippleAction::Off => {
                    let _ = std::process::Command::new("launchctl")
                        .args(["unload", &plist.to_string_lossy()])
                        .output();
                    let _ = std::process::Command::new("pkill")
                        .args(["-f", "ClickRipple"])
                        .output();
                    println!("点击涟漪：已关闭");
                    Ok(())
                }
                RippleAction::Combo { state } => {
                    let value = match state.to_lowercase().as_str() {
                        "on" | "1" | "true" => "on",
                        "off" | "0" | "false" => "off",
                        other => anyhow::bail!("只能是 on 或 off，收到：{other}"),
                    };
                    std::fs::create_dir_all(&paths.base)?;
                    std::fs::write(paths.base.join("ripple-combo"), value)?;
                    println!(
                        "连击聚合：{}",
                        if value == "on" {
                            "已开启（0.75 秒内连点会越点越大，≥3 级加白光、≥5 级再叠一层随机特效）"
                        } else {
                            "已关闭（每次都按基础强度播）"
                        }
                    );
                    Ok(())
                }
                RippleAction::List => {
                    for (name, description) in EFFECTS {
                        println!("  {:<10} {}", name, description);
                    }
                    Ok(())
                }
                RippleAction::Fx { name } => {
                    let name = name.to_lowercase();
                    if !EFFECTS.iter().any(|(effect, _)| *effect == name) {
                        anyhow::bail!("没有这个特效：{name}（w11cursor ripple list 看全部）");
                    }
                    std::fs::create_dir_all(&paths.base)?;
                    std::fs::write(paths.base.join("ripple-effect"), &name)?;
                    // 让运行中的 app 立刻放一个，验证切换成功
                    if let Ok(output) = std::process::Command::new("pgrep")
                        .args(["-f", "ClickRipple"])
                        .output()
                    {
                        if let Some(pid) = String::from_utf8_lossy(&output.stdout).lines().next() {
                            let _ = std::process::Command::new("kill")
                                .args(["-USR1", pid.trim()])
                                .output();
                        }
                    }
                    println!("点击特效已切换：{name}");
                    println!("试试点一下，或按 ⌃⌥R；⌃⌥⇧R 可循环切下一个");
                    Ok(())
                }
                RippleAction::Status => {
                    let current = std::fs::read_to_string(paths.base.join("ripple-effect"))
                        .unwrap_or_else(|_| "ripple".to_string());
                    println!("当前特效：{}", current.trim());
                    println!("进程：{}", if running() { "运行中" } else { "未运行" });
                    println!("自启 plist：{}", if plist.exists() { "已安装" } else { "未安装" });
                    println!("全部特效：w11cursor ripple list");
                    Ok(())
                }
                RippleAction::Test => {
                    let output = std::process::Command::new("pgrep").args(["-f", "ClickRipple"]).output()?;
                    let pid = String::from_utf8_lossy(&output.stdout)
                        .lines()
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if pid.is_empty() {
                        anyhow::bail!("ClickRipple 没在运行，先 w11cursor ripple on");
                    }
                    std::process::Command::new("kill").args(["-USR1", &pid]).output()?;
                    println!("已在鼠标位置放了一个涟漪（pid {pid}）");
                    Ok(())
                }
            }
        }
        Commands::Style { kind, strength } => {
            let kind = kind.to_lowercase();
            if !["flat", "metal", "bevel", "crisp", "glow", "shadow", "bold", "wire"]
                .contains(&kind.as_str())
            {
                anyhow::bail!(
                    "未知质感：{kind}（可用 flat/crisp/metal/bevel/glow/shadow/bold/wire）"
                );
            }
            std::fs::write(paths.base.join("cursor-style"), &kind)?;
            if let Some(value) = strength {
                std::fs::write(
                    paths.base.join("cursor-style-strength"),
                    format!("{}", value.clamp(0.0, 2.5)),
                )?;
            }
            palette::build(&paths)?;
            core::rotate_resume(&paths)?;
            println!(
                "质感 = {kind}，强度 = {}",
                strength.unwrap_or_else(palette::style_strength)
            );
            Ok(())
        }
        Commands::Bevel { strength } => {
            std::fs::write(paths.base.join("cursor-style"), "bevel")?;
            std::fs::write(
                paths.base.join("cursor-style-strength"),
                format!("{}", strength.clamp(0.0, 2.5)),
            )?;
            palette::build(&paths)?;
            core::rotate_resume(&paths)?;
            println!("立体感强度 = {}（0 扁平 / 1 默认 / 1.5 很强）", strength.clamp(0.0, 2.5));
            Ok(())
        }
        Commands::Wallpaper { path, apply } => {
            wallpaper::run(&paths, path.map(std::path::PathBuf::from), apply)
        }
        Commands::Appwatch { action } => match action {
            AppwatchAction::On | AppwatchAction::Off => {
                let mut rules = core::load_app_rules(&paths)?;
                rules.enabled = matches!(action, AppwatchAction::On);
                std::fs::write(
                    paths.app_rules(),
                    serde_json::to_string_pretty(&serde_json::json!({
                        "enabled": rules.enabled,
                        "fallback": rules.fallback,
                        "rules": rules.rules.iter().map(|rule| serde_json::json!({
                            "bundle": rule.bundle,
                            "color": rule.color,
                            "note": rule.note,
                        })).collect::<Vec<_>>(),
                    }))?,
                )?;
                println!("按前台 App 换色：{}", if rules.enabled { "已开启" } else { "已关闭" });
                if rules.enabled {
                    println!("菜单栏 App 运行中时生效；规则文件：{}", paths.app_rules().display());
                }
                Ok(())
            }
            AppwatchAction::List => {
                let rules = core::load_app_rules(&paths)?;
                println!("状态：{}", if rules.enabled { "开启" } else { "关闭" });
                println!("回落颜色：{}", rules.fallback.clone().unwrap_or_else(|| "(不切换)".into()));
                for rule in &rules.rules {
                    println!("  {:<32} → {:<10} {}", rule.bundle, rule.color, rule.note);
                }
                Ok(())
            }
            AppwatchAction::Edit => {
                core::load_app_rules(&paths)?;
                std::process::Command::new("/usr/bin/open")
                    .arg("-e")
                    .arg(paths.app_rules())
                    .spawn()?;
                Ok(())
            }
            AppwatchAction::Test => {
                let rules = core::load_app_rules(&paths)?;
                let bundle = core::frontmost_bundle();
                println!("功能开关：{}", if rules.enabled { "已开启" } else { "已关闭" });
                println!("前台 App：{}", bundle.clone().unwrap_or_else(|| "(读不到)".into()));
                let matched = bundle.as_ref().and_then(|bundle| {
                    rules.rules.iter().find(|rule| &rule.bundle == bundle)
                });
                match matched {
                    Some(rule) => println!("会切换为：{}（{}）", rule.color, rule.note),
                    None => match &rules.fallback {
                        Some(color) => println!("无匹配规则，回落到：{color}"),
                        None => println!("无匹配规则，不切换（规则文件：{}）", paths.app_rules().display()),
                    },
                }
                Ok(())
            }
            AppwatchAction::Path => {
                println!("{}", paths.app_rules().display());
                Ok(())
            }
        },
        Commands::Rotate { action } => match action {
            RotateAction::Start => core::rotate_start(&paths),
            RotateAction::Stop => core::rotate_stop(&paths),
            RotateAction::Status => core::rotate_status(&paths),
            RotateAction::Next | RotateAction::Run => {
                let index = core::rotate_next(&paths)?;
                let palette = core::load_palette(&paths)?;
                if let Some(entry) = palette.get(index) {
                    println!("已切换: {} ({})", entry.name, entry.hex);
                }
                Ok(())
            }
            RotateAction::Resume => {
                let index = core::rotate_resume(&paths)?;
                let palette = core::load_palette(&paths)?;
                if let Some(entry) = palette.get(index) {
                    println!("已恢复上次颜色: {} ({})", entry.name, entry.hex);
                }
                Ok(())
            }
            RotateAction::Goto { index } => {
                core::apply_index(&paths, index)?;
                Ok(())
            }
            RotateAction::List => {
                for (index, entry) in core::load_palette(&paths)?.iter().enumerate() {
                    println!("{:2}. {}\t{}", index + 1, entry.name, entry.hex);
                }
                Ok(())
            }
            RotateAction::Interval { seconds } => core::rotate_interval(&paths, seconds),
        },
    }
}
