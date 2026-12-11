use crate::core::{self, ColorEntry, Paths};
use crate::hotkey;
use anyhow::{anyhow, Result};
use muda::{IconMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use std::collections::HashMap;
use std::process::Command;
use std::sync::Arc;
use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::event_loop::EventLoopBuilder;
#[cfg(target_os = "macos")]
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

#[derive(Debug)]
enum UserEvent {
    Menu(MenuEvent),
    /// 定时心跳：刷新菜单、检查前台 App
    Tick,
}

static NEEDS_REFRESH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 全局热键回调（在 Carbon 事件里同步执行）
fn on_hotkey(id: u32) {
    let paths = Paths::new();
    let outcome = match id {
        1 => core::rotate_next(&paths).map(|_| ()),
        2 => {
            if core::rotation_running() {
                core::rotate_stop(&paths)
            } else {
                core::rotate_start(&paths)
            }
        }
        other => {
            eprintln!("w11cursor hotkey: 未知热键 id={other}");
            return;
        }
    };
    match &outcome {
        Ok(()) => {
            let cape = core::current_cape();
            let name = cape
                .strip_prefix("local.w11cursor.rotate.")
                .map(|rest| rest.to_string())
                .unwrap_or(cape.clone());
            let message = match id {
                1 => format!("⌃⌥C → 已切到 {name}"),
                _ => format!(
                    "⌃⌥⇧B → 自动轮换{}",
                    if core::rotation_running() { "已开启" } else { "已停止" }
                ),
            };
            eprintln!("w11cursor hotkey: {message}");
            // 顶部横幅提示，按了有反馈才知道生效
            let _ = std::process::Command::new("/usr/bin/osascript")
                .arg("-e")
                .arg(format!(
                    "display notification \"{}\" with title \"光标颜色\"",
                    message.replace('"', "")
                ))
                .spawn();
        }
        Err(error) => eprintln!("w11cursor hotkey: {error:#}"),
    }
    NEEDS_REFRESH.store(true, std::sync::atomic::Ordering::SeqCst);
}

struct AppState {
    palette: Vec<ColorEntry>,
    current: Option<usize>,
    running: bool,
    /// 上一次按 App 切换时用的颜色，避免重复 apply
    last_app_color: Option<String>,
    /// 前台 App 去抖：同一个 App 稳定停留超过这个时长才切
    pending_bundle: Option<String>,
    pending_since: Option<std::time::Instant>,
}

impl AppState {
    fn refresh(&mut self, paths: &Paths) {
        self.palette = core::load_palette(paths).unwrap_or_default();
        self.current = core::current_index(paths);
        self.running = core::rotation_running();
    }
}

fn load_icons(paths: &Paths, palette: &[ColorEntry], appearance: &str) -> HashMap<String, muda::Icon> {
    let mut icons = HashMap::new();
    for entry in palette {
        let path = paths
            .preview_dir
            .join(format!("{}.{}.png", entry.slug, appearance));
        if let Ok(image) = image::open(&path) {
            let rgba = image.to_rgba8();
            let (width, height) = rgba.dimensions();
            if let Ok(icon) = muda::Icon::from_rgba(rgba.into_raw(), width, height) {
                icons.insert(format!("{}.{}", entry.slug, appearance), icon);
            }
        }
    }
    icons
}

#[cfg(target_os = "macos")]
fn attributed_title(
    preview_path: &std::path::Path,
    hex: &str,
    text: &str,
) -> Option<objc2::rc::Retained<objc2_foundation::NSAttributedString>> {
    use objc2::AllocAnyThread;
    use objc2_app_kit::{
        NSAttributedStringAttachmentConveniences, NSColor, NSForegroundColorAttributeName, NSImage,
        NSTextAttachment,
    };
    use objc2_foundation::{NSAttributedString, NSMutableAttributedString, NSRange, NSString, NSSize};

    let attributed = NSMutableAttributedString::new();
    let path = NSString::from_str(&preview_path.to_string_lossy());
    if let Some(image) = NSImage::initWithContentsOfFile(NSImage::alloc(), &path) {
        image.setSize(NSSize::new(18.0, 18.0));
        let attachment = NSTextAttachment::new();
        attachment.setImage(Some(&image));
        attributed.appendAttributedString(
            &NSAttributedString::attributedStringWithAttachment(&attachment),
        );
        attributed.appendAttributedString(&NSAttributedString::from_nsstring(&NSString::from_str(
            "  ",
        )));
    } else {
        let square = NSMutableAttributedString::from_nsstring(&NSString::from_str("■  "));
        let value = hex.trim_start_matches('#');
        let parse = |start: usize| {
            u8::from_str_radix(&value[start..start + 2], 16).unwrap_or(0) as f64 / 255.0
        };
        let color =
            NSColor::colorWithSRGBRed_green_blue_alpha(parse(0), parse(2), parse(4), 1.0);
        unsafe {
            square.addAttribute_value_range(
                NSForegroundColorAttributeName,
                &color,
                NSRange::new(0, 1),
            );
        }
        attributed.appendAttributedString(&square);
    }
    attributed.appendAttributedString(&NSAttributedString::from_nsstring(&NSString::from_str(text)));
    Some(attributed.into_super())
}

fn build_menu(
    state: &AppState,
    icons: &HashMap<String, muda::Icon>,
    appearance: &str,
    paths: &Paths,
) -> Result<Menu> {
    let menu = Menu::new();
    let header = MenuItem::new("光标颜色", false, None);
    menu.append(&header)?;

    let current_text = if let Some(index) = state.current {
        if let Some(entry) = state.palette.get(index) {
            format!("当前：{}  {}", entry.name, entry.hex)
        } else {
            "当前：未知".to_string()
        }
    } else {
        "当前：系统默认 / 其他主题".to_string()
    };
    let current_item = MenuItem::new(current_text, false, None);
    menu.append(&current_item)?;
    menu.append(&PredefinedMenuItem::separator())?;

    if state.palette.is_empty() {
        let error = MenuItem::new("palette.json 读取失败", false, None);
        menu.append(&error)?;
    } else {
        for (index, entry) in state.palette.iter().enumerate() {
            let check = if state.current == Some(index) { "✓ " } else { "" };
            let title = format!("{}{}   {}", check, entry.name, entry.hex);
            let icon = icons.get(&format!("{}.{}", entry.slug, appearance)).cloned();
            let preview_path = paths
                .preview_dir
                .join(format!("{}.{}.png", entry.slug, appearance));
            let item = IconMenuItem::with_id(format!("color:{index}"), title.clone(), true, None, None);
            menu.append(&item)?;
            #[cfg(target_os = "macos")]
            if let Some(attributed) = attributed_title(&preview_path, &entry.hex, &title) {
                item.set_attributed_title(Some(&attributed));
            }
            if let Some(icon) = icon {
                item.set_icon(Some(icon));
            }
        }
    }

    menu.append(&PredefinedMenuItem::separator())?;
    let rotation_title = if state.running {
        "自动轮换：运行中（点击暂停）"
    } else {
        "自动轮换：已停止（点击开启）"
    };
    let rotation = MenuItem::with_id("toggle-rotation", rotation_title, true, None);
    menu.append(&rotation)?;
    let next = MenuItem::with_id("next-color", "立即随机切换", true, None);
    menu.append(&next)?;
    menu.append(&PredefinedMenuItem::separator())?;
    let white = MenuItem::with_id("white", "恢复白色（停止轮换）", true, None);
    menu.append(&white)?;
    let preview = MenuItem::with_id(
        "preview",
        format!("打开 {} 色预览", state.palette.len()),
        true,
        None,
    );
    menu.append(&preview)?;

    let hint = MenuItem::new("快捷键：⌃⌥C 下一色 / ⌃⌥⇧B 轮换开关", false, None);
    menu.append(&hint)?;

    menu.append(&PredefinedMenuItem::separator())?;
    let quit = MenuItem::with_id("quit", "退出菜单栏 App", true, None);
    menu.append(&quit)?;

    Ok(menu)
}

fn handle_event(
    id: &str,
    paths: &Paths,
    state: &mut AppState,
    tray: &TrayIcon,
    icons: &HashMap<String, muda::Icon>,
    appearance: &str,
) -> Result<()> {
    match id {
        "toggle-rotation" => {
            if state.running {
                core::rotate_stop(paths)?;
            } else {
                core::rotate_start(paths)?;
            }
        }
        "next-color" => {
            core::rotate_next(paths)?;
        }
        "white" => {
            let _ = core::rotate_stop(paths);
            core::apply_cape(&paths.light_cape())?;
        }
        "preview" => {
            let _ = Command::new("/usr/bin/open")
                .arg(
                    paths
                        .preview_dir
                        .join(format!("cursor-palette-{}.png", state.palette.len())),
                )
                .spawn();
        }
        "quit" => std::process::exit(0),
        other if other.starts_with("color:") => {
            let index: usize = other["color:".len()..]
                .parse()
                .map_err(|_| anyhow!("无效颜色索引: {other}"))?;
            core::apply_index(paths, index)?;
        }
        _ => {}
    }

    state.refresh(paths);
    let new_menu = build_menu(state, icons, appearance, paths)?;
    tray.set_menu(Some(Box::new(new_menu)));
    Ok(())
}

#[cfg(target_os = "macos")]
fn native_palette_icon() -> Result<Icon> {
    use objc2_app_kit::{NSFontWeightSemibold, NSImage, NSImageSymbolConfiguration};
    use objc2_foundation::NSString;
    use std::ptr::NonNull;

    let symbol_name = NSString::from_str("paintpalette.fill");
    let description = NSString::from_str("选择光标颜色");
    let ns_image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &symbol_name,
        Some(&description),
    )
    .ok_or_else(|| anyhow!("找不到 SF Symbol: paintpalette.fill"))?;
    let configuration = unsafe {
        NSImageSymbolConfiguration::configurationWithPointSize_weight(42.0, NSFontWeightSemibold)
    };
    let ns_image = ns_image
        .imageWithSymbolConfiguration(&configuration)
        .ok_or_else(|| anyhow!("SF Symbol 配置失败"))?;
    let tiff = ns_image
        .TIFFRepresentation()
        .ok_or_else(|| anyhow!("SF Symbol 无法生成 TIFF"))?;
    let length = tiff.length();
    let mut bytes = vec![0u8; length];
    unsafe {
        tiff.getBytes_length(
            NonNull::new_unchecked(bytes.as_mut_ptr().cast()),
            length,
        );
    }
    let rgba = image::load_from_memory(&bytes)
        .map_err(|error| anyhow!("解析 SF Symbol 图标失败: {error}"))?
        .to_rgba8();
    let rgba = image::imageops::resize(&rgba, 36, 36, image::imageops::FilterType::Lanczos3);
    let (width, height) = rgba.dimensions();
    Icon::from_rgba_with_scale(rgba.into_raw(), width, height, 2.0)
        .map_err(|error| anyhow!("生成菜单栏原生图标失败: {error}"))
}

/// 用当前颜色的圆角色块当菜单栏图标：浅色/深色菜单栏下都清晰可见，
/// 同时本身就是“现在是什么颜色”的提示。
fn swatch_icon(hex: &str) -> Result<Icon> {
    let value = hex.trim_start_matches('#');
    let parse = |start: usize| {
        u8::from_str_radix(value.get(start..start + 2).unwrap_or("80"), 16).unwrap_or(128)
    };
    let (red, green, blue) = (parse(0), parse(2), parse(4));
    let scale = 2u32;
    let size = 18 * scale;
    let side = size as f32;
    let radius = 5.0 * scale as f32;
    let border = 1.4 * scale as f32;
    let mut image = image::RgbaImage::new(size, size);
    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let dx = (radius - fx).max(fx - (side - radius)).max(0.0);
            let dy = (radius - fy).max(fy - (side - radius)).max(0.0);
            let distance = (dx * dx + dy * dy).sqrt();
            if distance > radius {
                continue;
            }
            let inset = radius - distance;
            let pixel = if inset < border {
                image::Rgba([48, 48, 54, 235])
            } else {
                image::Rgba([red, green, blue, 255])
            };
            image.put_pixel(x, y, pixel);
        }
    }
    Icon::from_rgba_with_scale(image.into_raw(), size, size, scale as f64)
        .map_err(|error| anyhow!("生成色块图标失败: {error}"))
}

fn current_swatch(state: &AppState, _paths: &Paths) -> Result<Icon> {
    let hex = state
        .current
        .and_then(|index| state.palette.get(index))
        .map(|entry| entry.hex.clone())
        .unwrap_or_else(|| "#A0A0AA".to_string());
    swatch_icon(&hex)
}

fn make_tray_icon() -> Result<Icon> {
    #[cfg(target_os = "macos")]
    {
        if let Ok(icon) = native_palette_icon() {
            return Ok(icon);
        }
    }
    make_color_wheel_icon()
}

fn make_color_wheel_icon() -> Result<Icon> {
    let scale = 4u32;
    let size = 22u32 * scale;
    let center = (size as f32 - 1.0) / 2.0;
    let colors = [
        [255, 107, 107, 255],
        [255, 169, 77, 255],
        [255, 224, 102, 255],
        [105, 219, 124, 255],
        [77, 171, 247, 255],
        [177, 151, 252, 255],
    ];
    let mut image = image::RgbaImage::new(size, size);
    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 + 0.5 - center) / scale as f32;
            let dy = (y as f32 + 0.5 - center) / scale as f32;
            let distance = (dx * dx + dy * dy).sqrt();
            if distance > 10.0 || distance < 3.2 {
                continue;
            }
            if distance > 9.2 {
                image.put_pixel(x, y, image::Rgba([46, 46, 52, 255]));
                continue;
            }
            let angle = dy.atan2(dx);
            let sector = (((angle + std::f32::consts::PI) / (2.0 * std::f32::consts::PI)) * 6.0)
                as usize
                % 6;
            image.put_pixel(x, y, image::Rgba(colors[sector]));
        }
    }
    let resized = image::imageops::resize(&image, 36, 36, image::imageops::FilterType::Lanczos3);
    Icon::from_rgba_with_scale(resized.into_raw(), 36, 36, 2.0)
        .map_err(|error| anyhow!("生成菜单栏图标失败: {error}"))
}

pub fn run(paths: Paths) -> Result<()> {
    let mut state = AppState {
        palette: Vec::new(),
        current: None,
        running: false,
        last_app_color: None,
        pending_bundle: None,
        pending_since: None,
    };
    state.refresh(&paths);
    let appearance = core::appearance();
    let icons = load_icons(&paths, &state.palette, &appearance);

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    #[cfg(target_os = "macos")]
    {
        let mut event_loop = event_loop;
        event_loop.set_activation_policy(ActivationPolicy::Accessory);
        return run_loop(event_loop, paths, state, icons, appearance);
    }
    #[cfg(not(target_os = "macos"))]
    {
        anyhow::bail!("菜单栏 App 仅支持 macOS")
    }
}

#[cfg(target_os = "macos")]
fn run_loop(
    event_loop: EventLoop<UserEvent>,
    paths: Paths,
    mut state: AppState,
    icons: HashMap<String, muda::Icon>,
    appearance: String,
) -> Result<()> {
    let proxy = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        let _ = proxy.send_event(UserEvent::Menu(event));
    })));

    // 注册全局热键：⌃⌥C 换下一色，⌃⌥⇧B 开关自动轮换
    match hotkey::install(
        on_hotkey,
        &[
            (1, 8, hotkey::MOD_CONTROL | hotkey::MOD_OPTION), // C
            (2, 11, hotkey::MOD_CONTROL | hotkey::MOD_OPTION | hotkey::MOD_SHIFT), // B
        ],
    ) {
        Ok(()) => eprintln!("w11cursor menu: 全局热键已注册（⌃⌥C / ⌃⌥⇧B）"),
        Err(error) => eprintln!("w11cursor menu: 热键注册失败：{error:#}"),
    }

    // 心跳线程：驱动菜单刷新 + 前台 App 检测
    {
        let proxy = event_loop.create_proxy();
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_millis(1200));
            if proxy.send_event(UserEvent::Tick).is_err() {
                break;
            }
        });
    }

    let menu = build_menu(&state, &icons, &appearance, &paths)?;
    let tray = TrayIconBuilder::new()
        .with_tooltip("光标颜色")
        .with_autosave_name("CursorPalette")
        .with_menu(Box::new(menu))
        .with_icon(current_swatch(&state, &paths).or_else(|_| make_tray_icon())?)
        .build()
        .map_err(|error| anyhow!("创建菜单栏图标失败: {error}"))?;
    eprintln!("w11cursor menu: 状态栏图标已创建 (id={:?})", tray.id());

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => eprintln!("w11cursor menu: 事件循环已启动"),
            Event::UserEvent(UserEvent::Tick) => {
                let mut dirty =
                    NEEDS_REFRESH.swap(false, std::sync::atomic::Ordering::SeqCst);
                // 按前台 App 换色：前台 App 稳定 2 秒才切，且颜色已经对就不重复 apply
                let front = core::frontmost_bundle();
                match front {
                    Some(bundle) => {
                        if state.pending_bundle.as_deref() != Some(bundle.as_str()) {
                            state.pending_bundle = Some(bundle);
                            state.pending_since = Some(std::time::Instant::now());
                        } else if let Some(since) = state.pending_since {
                            if since.elapsed() >= std::time::Duration::from_secs(2) {
                                if let Some(slug) = core::color_for_frontmost(&paths) {
                                    let already = core::current_slug().as_deref() == Some(slug.as_str());
                                    if !already && state.last_app_color.as_deref() != Some(slug.as_str()) {
                                        match core::apply_named(&paths, &slug) {
                                            Ok(()) => {
                                                state.last_app_color = Some(slug.clone());
                                                dirty = true;
                                            }
                                            Err(error) => eprintln!(
                                                "w11cursor menu: 按 App 换色失败：{error:#}"
                                            ),
                                        }
                                    }
                                }
                            }
                        }
                    }
                    None => {
                        state.pending_bundle = None;
                        state.pending_since = None;
                    }
                }
                if dirty {
                    state.refresh(&paths);
                    if let Ok(icon) = current_swatch(&state, &paths) {
                        let _ = tray.set_icon(Some(icon));
                    }
                    if let Ok(menu) = build_menu(&state, &icons, &appearance, &paths) {
                        tray.set_menu(Some(Box::new(menu)));
                    }
                }
            }
            Event::UserEvent(UserEvent::Menu(event)) => {
                let id = event.id().0.clone();
                if let Err(error) =
                    handle_event(&id, &paths, &mut state, &tray, &icons, &appearance)
                {
                    eprintln!("w11cursor menu: {error:#}");
                }
            }
            _ => {}
        }
    });
}
