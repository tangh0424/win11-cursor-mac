use anyhow::{anyhow, bail, Context, Result};
use chrono::Local;
use image::imageops::FilterType;
use image::RgbaImage;
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

pub const MOUSECLOAK: &str = "/Applications/Mousecape.app/Contents/MacOS/mousecloak";

#[derive(Debug, Clone, Deserialize)]
pub struct ColorEntry {
    pub name: String,
    pub slug: String,
    pub hex: String,
}

#[derive(Debug, Clone)]
pub struct Paths {
    pub base: PathBuf,
    pub rotate_dir: PathBuf,
    pub preview_dir: PathBuf,
    pub palette: PathBuf,
    pub state: PathBuf,
    pub rotate_log: PathBuf,
    pub rotate_plist: PathBuf,
}

impl Paths {
    pub fn new() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let base = home.join("Library/Application Support/Mousecape");
        Self {
            rotate_dir: base.join("capes/rotate"),
            preview_dir: base.join("cursor-previews"),
            palette: base.join("palette.json"),
            state: base.join("rotate-state"),
            rotate_log: home.join("Library/Logs/w11cursor-rotate.log"),
            rotate_plist: home.join("Library/LaunchAgents/local.w11cursor.rotate.plist"),
            base,
        }
    }

    pub fn app_rules(&self) -> PathBuf {
        self.base.join("app-colors.json")
    }

    pub fn light_cape(&self) -> PathBuf {
        self.base.join("capes/local.w11concept.light.cape")
    }
    pub fn dark_cape(&self) -> PathBuf {
        self.base.join("capes/local.w11concept.dark.cape")
    }
    pub fn pink_cape(&self) -> PathBuf {
        self.base.join("capes/local.w11concept.pink.cape")
    }
    pub fn pink_dark_cape(&self) -> PathBuf {
        self.base.join("capes/local.w11concept.pink-dark.cape")
    }
    pub fn rotate_cape(&self, slug: &str, appearance: &str) -> PathBuf {
        self.rotate_dir.join(format!("{slug}.{appearance}.cape"))
    }
}

pub fn load_palette(paths: &Paths) -> Result<Vec<ColorEntry>> {
    let file = fs::File::open(&paths.palette)
        .with_context(|| format!("打开调色板失败: {}", paths.palette.display()))?;
    let entries: Vec<ColorEntry> = serde_json::from_reader(file).context("解析 palette.json 失败")?;
    Ok(entries)
}

/// 每次切换随机选一套边框：黑边 / 白边（同一颜色，两种描边）
pub fn random_appearance() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.subsec_nanos())
        .unwrap_or(0);
    // subsec_nanos 实际粒度常是微秒（未位恒 0），所以先降到微秒再加 pid 混合一下
    let mix = nanos / 1000 + std::process::id();
    if mix % 2 == 0 { "light".to_string() } else { "dark".to_string() }
}

pub fn appearance() -> String {
    // The light capes are the ones that keep the black outline the user wants.
    // Do not follow macOS appearance here: the dark capes are outline-less.
    "light".to_string()
}

pub fn apply_cape(path: &Path) -> Result<()> {
    if !path.exists() {
        bail!("找不到 cape: {}", path.display());
    }

    // Capture the exact cursor name before mousecloak replaces the registered
    // bitmaps. After the apply, the current on-screen bitmap still belongs to
    // the old registration, so this is the only reliable moment to identify it.
    let t0 = std::time::Instant::now();
    let target = capture_refresh_target();
    eprintln!("[timing] capture_target={:.1}ms", t0.elapsed().as_secs_f64() * 1000.0);

    // The new image can be bound to the current shape before the full
    // mousecloak apply finishes. mousecloak then updates all remaining shapes;
    // the user-visible cursor is already the new color.
    if let Some(target) = target.as_ref() {
        let t1 = std::time::Instant::now();
        let _ = apply_cape_image_immediately(path, &target.name);
        eprintln!("[timing] direct_register={:.1}ms", t1.elapsed().as_secs_f64() * 1000.0);
    }

    let t2 = std::time::Instant::now();
    let output = Command::new(MOUSECLOAK)
        .arg("--apply")
        .arg(path)
        .output()
        .with_context(|| format!("启动 mousecloak 失败: {}", MOUSECLOAK))?;
    if !output.status.success() {
        bail!(
            "mousecloak 应用失败: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    println!("{}", String::from_utf8_lossy(&output.stdout).trim());
    eprintln!("[timing] mousecloak={:.1}ms", t2.elapsed().as_secs_f64() * 1000.0);
    force_cursor_refresh(target.as_ref());
    // Menu tracking can swallow the synthetic event; retry right after the menu closes.
    let target_retry = target.clone();
    let _ = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(80));
        force_cursor_refresh(target_retry.as_ref());
        std::thread::sleep(std::time::Duration::from_millis(120));
        force_cursor_refresh(target_retry.as_ref());
    });
    Ok(())
}

#[cfg(target_os = "macos")]
mod cgs_private {
    use std::ffi::c_void;
    use std::os::raw::{c_char, c_int};

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct CGPoint {
        pub x: f64,
        pub y: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct CGSize {
        pub width: f64,
        pub height: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct CGRect {
        pub origin: CGPoint,
        pub size: CGSize,
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        pub fn CGSMainConnectionID() -> c_int;
        pub fn CGSGetGlobalCursorDataSize(cid: c_int, out_size: *mut c_int) -> c_int;
        pub fn CGSGetGlobalCursorData(
            cid: c_int,
            data: *mut c_void,
            out_data_size: *mut c_int,
            out_row_bytes: *mut c_int,
            out_rect: *mut CGRect,
            out_hot_spot: *mut CGPoint,
            out_depth: *mut c_int,
            out_components: *mut c_int,
            out_bits_per_component: *mut c_int,
        ) -> c_int;
        pub fn CGSGetRegisteredCursorDataSize(
            cid: c_int,
            cursor_name: *const c_char,
            out_size: *mut usize,
        ) -> c_int;
        pub fn CGSGetRegisteredCursorData2(
            cid: c_int,
            cursor_name: *const c_char,
            data: *mut c_void,
            data_size: *mut usize,
            bytes_per_row: *mut c_int,
            image_size: *mut CGSize,
            cursor_size: *mut CGSize,
            hot_spot: *mut CGPoint,
            bits_per_pixel: *mut c_int,
            samples_per_pixel: *mut c_int,
            bits_per_sample: *mut c_int,
            frame_count: *mut c_int,
            frame_duration: *mut f32,
        ) -> c_int;
        pub fn CGSSetConnectionProperty(
            cid: c_int,
            target_cid: c_int,
            key: *mut c_void,
            value: *mut c_void,
        ) -> c_int;
        pub fn CGSSetRegisteredCursor(
            cid: c_int,
            cursor_name: *const c_char,
            seed: *mut c_int,
        ) -> c_int;
        pub fn CGSRegisterCursorWithImages(
            cid: c_int,
            cursor_name: *const c_char,
            set_globally: bool,
            instantly: bool,
            cursor_size: CGSize,
            hot_spot: CGPoint,
            frame_count: usize,
            frame_duration: f64,
            images: *mut c_void,
            seed: *mut c_int,
        ) -> c_int;
        pub fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
        pub fn CGColorSpaceRelease(space: *mut c_void);
        pub fn CGDataProviderCreateWithCFData(data: *mut c_void) -> *mut c_void;
        pub fn CGImageCreate(
            width: usize,
            height: usize,
            bits_per_component: usize,
            bits_per_pixel: usize,
            bytes_per_row: usize,
            space: *mut c_void,
            bitmap_info: u32,
            provider: *mut c_void,
            decode: *const f64,
            should_interpolate: bool,
            intent: u32,
        ) -> *mut c_void;
        pub fn CGImageRelease(image: *mut c_void);
        pub fn CFDataCreate(alloc: *mut c_void, bytes: *const u8, length: isize) -> *mut c_void;
        pub fn CFArrayCreate(
            alloc: *mut c_void,
            values: *const *const c_void,
            num_values: isize,
            callbacks: *const c_void,
        ) -> *mut c_void;
        pub fn CFStringCreateWithCString(
            alloc: *mut c_void,
            c_str: *const c_char,
            encoding: u32,
        ) -> *mut c_void;
        pub fn CFRelease(value: *mut c_void);
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        pub static kCFBooleanTrue: *mut c_void;
    }
}

#[cfg(target_os = "macos")]
const CURSOR_NAMES: &[&str] = &[
    "com.apple.coregraphics.ArrowS",
    "com.apple.coregraphics.IBeamS",
    "com.apple.cursor.13",
    "com.apple.coregraphics.Alias",
    "com.apple.coregraphics.Arrow",
    "com.apple.coregraphics.IBeam",
    "com.apple.coregraphics.ArrowCtx",
    "com.apple.coregraphics.Copy",
    "com.apple.coregraphics.Move",
    "com.apple.coregraphics.Wait",
    "com.apple.coregraphics.Empty",
    "com.apple.cursor.3",
    "com.apple.cursor.4",
    "com.apple.cursor.7",
    "com.apple.cursor.8",
    "com.apple.cursor.17",
    "com.apple.cursor.18",
    "com.apple.cursor.19",
    "com.apple.cursor.20",
    "com.apple.cursor.21",
    "com.apple.cursor.22",
    "com.apple.cursor.23",
    "com.apple.cursor.25",
    "com.apple.cursor.26",
    "com.apple.cursor.27",
    "com.apple.cursor.28",
    "com.apple.cursor.29",
    "com.apple.cursor.30",
    "com.apple.cursor.31",
    "com.apple.cursor.32",
    "com.apple.cursor.33",
    "com.apple.cursor.34",
    "com.apple.cursor.35",
    "com.apple.cursor.36",
    "com.apple.cursor.37",
    "com.apple.cursor.38",
    "com.apple.cursor.39",
    "com.apple.cursor.40",
];

#[derive(Clone)]
struct RefreshTarget {
    name: String,
    before: Vec<u8>,
}

#[cfg(target_os = "macos")]
fn read_global_cursor_bytes(cid: i32) -> Option<Vec<u8>> {
    use std::os::raw::c_int;

    unsafe {
        let mut size: c_int = 0;
        if cgs_private::CGSGetGlobalCursorDataSize(cid, &mut size) != 0 || size <= 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        let mut data_size = size;
        let mut row_bytes: c_int = 0;
        let mut rect = cgs_private::CGRect::default();
        let mut hot_spot = cgs_private::CGPoint::default();
        let mut depth: c_int = 0;
        let mut components: c_int = 0;
        let mut bits_per_component: c_int = 0;
        if cgs_private::CGSGetGlobalCursorData(
            cid,
            data.as_mut_ptr().cast(),
            &mut data_size,
            &mut row_bytes,
            &mut rect,
            &mut hot_spot,
            &mut depth,
            &mut components,
            &mut bits_per_component,
        ) != 0
            || data_size <= 0
            || row_bytes <= 0
        {
            return None;
        }
        let len = (data_size as usize).min(data.len());
        Some(data[..len].to_vec())
    }
}

#[cfg(target_os = "macos")]
fn read_registered_cursor_bytes(cid: i32, name: &str) -> Option<Vec<u8>> {
    use std::ffi::CString;
    use std::os::raw::c_int;

    let name = CString::new(name).ok()?;
    unsafe {
        let mut size: usize = 0;
        if cgs_private::CGSGetRegisteredCursorDataSize(cid, name.as_ptr(), &mut size) != 0
            || size == 0
        {
            return None;
        }
        let mut data = vec![0u8; size];
        let mut data_size = size;
        let mut row_bytes: c_int = 0;
        let mut image_size = cgs_private::CGSize::default();
        let mut cursor_size = cgs_private::CGSize::default();
        let mut hot_spot = cgs_private::CGPoint::default();
        let mut bits_per_pixel: c_int = 0;
        let mut samples_per_pixel: c_int = 0;
        let mut bits_per_sample: c_int = 0;
        let mut frame_count: c_int = 1;
        let mut frame_duration: f32 = 0.0;
        if cgs_private::CGSGetRegisteredCursorData2(
            cid,
            name.as_ptr(),
            data.as_mut_ptr().cast(),
            &mut data_size,
            &mut row_bytes,
            &mut image_size,
            &mut cursor_size,
            &mut hot_spot,
            &mut bits_per_pixel,
            &mut samples_per_pixel,
            &mut bits_per_sample,
            &mut frame_count,
            &mut frame_duration,
        ) != 0
            || data_size == 0
            || row_bytes <= 0
        {
            return None;
        }
        let len = data_size.min(data.len());
        Some(data[..len].to_vec())
    }
}

#[cfg(target_os = "macos")]
fn enable_background_cursor(cid: i32) -> bool {
    unsafe {
        let key = cgs_private::CFStringCreateWithCString(
            std::ptr::null_mut(),
            b"SetsCursorInBackground\0".as_ptr().cast(),
            0x0800_0100,
        );
        if key.is_null() {
            return false;
        }
        let err = cgs_private::CGSSetConnectionProperty(
            cid,
            cid,
            key,
            cgs_private::kCFBooleanTrue,
        );
        cgs_private::CFRelease(key);
        err == 0
    }
}

/// Register the newly selected cape's image for the current shape before the
/// slower mousecloak process finishes. This makes the visible cursor change
/// within about a millisecond; mousecloak still updates every other shape.
#[cfg(target_os = "macos")]
fn apply_cape_image_immediately(path: &Path, name: &str) -> bool {
    use std::ffi::CString;

    let Ok(value) = plist::Value::from_file(path) else {
        return false;
    };
    let Some(cursors) = value
        .as_dictionary()
        .and_then(|d| d.get("Cursors"))
        .and_then(|v| v.as_dictionary())
    else {
        return false;
    };
    let Some(entry) = cursors.get(name).and_then(|v| v.as_dictionary()) else {
        return false;
    };
    let Some(reps) = entry.get("Representations").and_then(|v| v.as_array()) else {
        return false;
    };
    let Some(png) = reps.iter().find_map(|v| v.as_data()) else {
        return false;
    };
    let number = |key: &str| {
        entry
            .get(key)
            .and_then(|v| v.as_real().or_else(|| v.as_signed_integer().map(|n| n as f64)))
    };
    let Some(width) = number("PointsWide").filter(|n| *n > 0.0) else {
        return false;
    };
    let Some(height) = number("PointsHigh").filter(|n| *n > 0.0) else {
        return false;
    };
    let hot_x = number("HotSpotX").unwrap_or(0.0);
    let hot_y = number("HotSpotY").unwrap_or(0.0);

    let Ok(decoded) = image::load_from_memory(png) else {
        return false;
    };
    let rgba = image::imageops::resize(
        &decoded.to_rgba8(),
        width.round() as u32,
        height.round() as u32,
        FilterType::Lanczos3,
    );
    let image_width = rgba.width() as usize;
    let image_height = rgba.height() as usize;
    let mut raw = rgba.into_raw();
    // CoreGraphics expects premultiplied RGBA for kCGImageAlphaPremultipliedLast.
    for px in raw.chunks_exact_mut(4) {
        let a = px[3] as u32;
        for channel in &mut px[..3] {
            *channel = ((*channel as u32 * a + 127) / 255) as u8;
        }
    }

    let Ok(name) = CString::new(name) else {
        return false;
    };
    unsafe {
        let cid = cgs_private::CGSMainConnectionID();
        if cid <= 0 {
            return false;
        }
        let cf_data =
            cgs_private::CFDataCreate(std::ptr::null_mut(), raw.as_ptr(), raw.len() as isize);
        if cf_data.is_null() {
            return false;
        }
        let provider = cgs_private::CGDataProviderCreateWithCFData(cf_data);
        let space = cgs_private::CGColorSpaceCreateDeviceRGB();
        if provider.is_null() || space.is_null() {
            cgs_private::CFRelease(cf_data);
            if !provider.is_null() {
                cgs_private::CFRelease(provider);
            }
            if !space.is_null() {
                cgs_private::CGColorSpaceRelease(space);
            }
            return false;
        }
        let image = cgs_private::CGImageCreate(
            image_width,
            image_height,
            8,
            32,
            image_width * 4,
            space,
            1, // kCGImageAlphaPremultipliedLast
            provider,
            std::ptr::null(),
            true,
            0,
        );
        cgs_private::CFRelease(provider);
        cgs_private::CFRelease(cf_data);
        cgs_private::CGColorSpaceRelease(space);
        if image.is_null() {
            return false;
        }

        enable_background_cursor(cid);
        let values: [*const std::ffi::c_void; 1] = [image];
        let array = cgs_private::CFArrayCreate(
            std::ptr::null_mut(),
            values.as_ptr(),
            1,
            std::ptr::null(),
        );
        let mut seed = 0;
        let err = cgs_private::CGSRegisterCursorWithImages(
            cid,
            name.as_ptr(),
            true,
            true,
            cgs_private::CGSize {
                width,
                height,
            },
            cgs_private::CGPoint {
                x: hot_x,
                y: hot_y,
            },
            1,
            1.0,
            array,
            &mut seed,
        );
        if !array.is_null() {
            cgs_private::CFRelease(array);
        }
        cgs_private::CGImageRelease(image);
        if err == 0 {
            eprintln!(
                "fast cursor refresh: {} {}x{} err={} seed={}",
                String::from_utf8_lossy(name.to_bytes()),
                width,
                height,
                err,
                seed
            );
        }
        err == 0
    }
}

#[cfg(not(target_os = "macos"))]
fn apply_cape_image_immediately(_path: &Path, _name: &str) -> bool {
    false
}

#[cfg(target_os = "macos")]
static TARGET_NAME_CACHE: Mutex<Option<String>> = Mutex::new(None);

/// Warm the exact-name lookup once at menu-app startup. The first scan reads
/// every registered shape; subsequent clicks only revalidate the cached name.
pub fn warm_cursor_target_cache() {
    let _ = capture_refresh_target();
}

#[cfg(target_os = "macos")]
fn capture_refresh_target() -> Option<RefreshTarget> {
    unsafe {
        let cid = cgs_private::CGSMainConnectionID();
        if cid <= 0 {
            return None;
        }
        let before = read_global_cursor_bytes(cid)?;

        let cached = TARGET_NAME_CACHE
            .lock()
            .ok()
            .and_then(|guard| guard.clone());
        if let Some(name) = cached {
            if let Some(bytes) = read_registered_cursor_bytes(cid, &name) {
                if bytes == before {
                    return Some(RefreshTarget { name, before });
                }
            }
        }

        for name in CURSOR_NAMES {
            let Some(bytes) = read_registered_cursor_bytes(cid, name) else {
                continue;
            };
            if bytes == before {
                if let Ok(mut cache) = TARGET_NAME_CACHE.lock() {
                    *cache = Some((*name).to_string());
                }
                return Some(RefreshTarget {
                    name: (*name).to_string(),
                    before,
                });
            }
        }
    }
    None
}

#[cfg(not(target_os = "macos"))]
fn capture_refresh_target() -> Option<RefreshTarget> {
    None
}

#[cfg(target_os = "macos")]
fn force_cursor_refresh(target: Option<&RefreshTarget>) {
    use std::ffi::CString;
    use std::sync::Mutex;

    static REFRESH_LOCK: Mutex<()> = Mutex::new(());
    let _guard = REFRESH_LOCK.lock().ok();

    let Some(target) = target else {
        return;
    };

    unsafe {
        let cid = cgs_private::CGSMainConnectionID();
        if cid <= 0 {
            return;
        }

        // Background/accessory apps are otherwise silently ignored by
        // CGSSetRegisteredCursor, even though it returns kCGErrorSuccess.
        let key = cgs_private::CFStringCreateWithCString(
            std::ptr::null_mut(),
            b"SetsCursorInBackground\0".as_ptr().cast(),
            0x0800_0100,
        );
        if key.is_null() {
            return;
        }
        let _ = cgs_private::CGSSetConnectionProperty(
            cid,
            cid,
            key,
            cgs_private::kCFBooleanTrue,
        );
        cgs_private::CFRelease(key);

        // If the user moved onto a different cursor shape after we snapshotted,
        // do not force the old shape back. The next click will capture the new
        // shape and refresh it instead.
        let Some(current) = read_global_cursor_bytes(cid) else {
            return;
        };
        if current != target.before {
            return;
        }

        let Ok(name) = CString::new(target.name.as_str()) else {
            return;
        };
        let mut seed = 0;
        let _ = cgs_private::CGSSetRegisteredCursor(cid, name.as_ptr(), &mut seed);
    }
}

#[cfg(not(target_os = "macos"))]
fn force_cursor_refresh(_target: Option<&RefreshTarget>) {}

pub fn reset_cursor() -> Result<()> {
    let output = Command::new(MOUSECLOAK)
        .arg("--reset")
        .output()
        .context("启动 mousecloak 失败")?;
    if !output.status.success() {
        bail!(
            "恢复系统光标失败: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    println!("已还原为系统原版光标");
    Ok(())
}

pub fn current_cape() -> String {
    let output = Command::new("/usr/bin/defaults")
        .args([
            "-currentHost",
            "read",
            "com.alexzielenski.Mousecape",
            "MCAppliedCursor",
        ])
        .output();
    if let Ok(output) = output {
        if output.status.success() {
            return String::from_utf8_lossy(&output.stdout).trim().to_string();
        }
    }
    String::new()
}

/// 当前生效的是哪个颜色的 slug（"local.w11cursor.rotate.grape.dark" → "grape"）
pub fn current_slug() -> Option<String> {
    let cape = current_cape();
    let rest = cape.strip_prefix("local.w11cursor.rotate.")?;
    Some(rest.split('.').next()?.to_string())
}

pub fn current_index(paths: &Paths) -> Option<usize> {
    let cape = current_cape();
    if cape == "local.w11concept.pink" {
        return Some(0);
    }
    let rest = cape.strip_prefix("local.w11cursor.rotate.")?;
    let slug = rest.split('.').next()?;
    let palette = load_palette(paths).ok()?;
    palette.iter().position(|entry| entry.slug == slug)
}

pub fn read_state(paths: &Paths) -> i64 {
    fs::read_to_string(&paths.state)
        .ok()
        .and_then(|value| value.trim().parse::<i64>().ok())
        .unwrap_or(-1)
}

pub fn write_state(paths: &Paths, index: usize) -> Result<()> {
    fs::write(&paths.state, index.to_string()).context("写入 rotate-state 失败")
}

pub fn append_rotate_log(paths: &Paths, text: &str) -> Result<()> {
    let line = format!("{} {}\n", Local::now().format("%Y-%m-%d %H:%M:%S"), text);
    use std::io::Write;
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&paths.rotate_log)
        .with_context(|| format!("打开日志失败: {}", paths.rotate_log.display()))?;
    file.write_all(line.as_bytes()).context("写入日志失败")
}

pub fn apply_index(paths: &Paths, index: usize) -> Result<usize> {
    let palette = load_palette(paths)?;
    let entry = palette
        .get(index)
        .ok_or_else(|| anyhow!("颜色索引超出范围: {index}"))?;
    let appearance = random_appearance();
    let cape = paths.rotate_cape(&entry.slug, &appearance);
    apply_cape(&cape)?;
    write_state(paths, index)?;
    append_rotate_log(
        paths,
        &format!("goto {} ({}) {}", entry.name, entry.hex, appearance),
    )?;
    Ok(index)
}

pub fn apply_named(paths: &Paths, color: &str) -> Result<()> {
    match color {
        "white" | "light" => apply_cape(&paths.light_cape()),
        "dark" => apply_cape(&paths.dark_cape()),
        "pink" => apply_cape(&paths.pink_cape()),
        "pink-dark" => apply_cape(&paths.pink_dark_cape()),
        "off" | "reset" => reset_cursor(),
        "wallpaper" | "壁纸" => {
            crate::wallpaper::ensure_capes(paths)?;
            let appearance = random_appearance();
            apply_cape(&crate::wallpaper::wallpaper_cape(paths, &appearance))
        }
        other => {
            let palette = load_palette(paths)?;
            let index = palette
                .iter()
                .position(|entry| entry.slug == other || entry.name == other)
                .ok_or_else(|| anyhow!("未知颜色: {other}"))?;
            apply_index(paths, index)?;
            Ok(())
        }
    }
}

pub fn rotation_running() -> bool {
    let output = Command::new("launchctl").arg("list").output();
    if let Ok(output) = output {
        return String::from_utf8_lossy(&output.stdout).contains("local.w11cursor.rotate");
    }
    false
}

pub fn rotate_next(paths: &Paths) -> Result<usize> {
    let palette = load_palette(paths)?;
    if palette.is_empty() {
        bail!("调色板为空");
    }
    let last = read_state(paths);
    let previous = if last >= 0 {
        Some((last as usize) % palette.len())
    } else {
        None
    };
    let mut index = random_index(palette.len());
    if palette.len() > 1 && Some(index) == previous {
        index = (index + 1 + random_index(palette.len() - 1)) % palette.len();
    }
    apply_index(paths, index)
}

fn random_index(len: usize) -> usize {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut x = nanos ^ ((std::process::id() as u64) << 32) ^ (len as u64).rotate_left(17);
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    (x % len as u64) as usize
}

pub fn rotate_resume(paths: &Paths) -> Result<usize> {
    let palette = load_palette(paths)?;
    if palette.is_empty() {
        bail!("调色板为空");
    }
    let last = read_state(paths);
    let index = if last < 0 { 0 } else { (last as usize) % palette.len() };
    apply_index(paths, index)
}

fn persist_rotate_interval(paths: &Paths, seconds: i64) -> Result<()> {
    let mut value = plist::Value::from_file(&paths.rotate_plist)
        .with_context(|| format!("读取失败: {}", paths.rotate_plist.display()))?;
    let dict = value
        .as_dictionary_mut()
        .ok_or_else(|| anyhow!("rotate plist 格式不正确"))?;
    dict.insert(
        "StartInterval".to_string(),
        plist::Value::Integer(seconds.into()),
    );
    value.to_file_xml(&paths.rotate_plist)?;
    Ok(())
}

const ROTATE_SECONDS: i64 = 1800;

pub fn rotate_start(paths: &Paths) -> Result<()> {
    persist_rotate_interval(paths, ROTATE_SECONDS)?;
    let _ = Command::new("launchctl")
        .args(["unload", &paths.rotate_plist.to_string_lossy()])
        .output();
    let output = Command::new("launchctl")
        .args(["load", "-w", &paths.rotate_plist.to_string_lossy()])
        .output()
        .context("启动轮换服务失败")?;
    if !output.status.success() {
        bail!(
            "启动轮换服务失败: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    rotate_next(paths)?;
    println!("已开启自动随机轮换：每 1800 秒换一次（可用 w11cursor rotate stop 停止）");
    Ok(())
}

pub fn rotate_stop(paths: &Paths) -> Result<()> {
    let _ = Command::new("launchctl")
        .args(["unload", &paths.rotate_plist.to_string_lossy()])
        .output();
    println!("已停止自动轮换，当前颜色保持不变");
    Ok(())
}

fn plist_integer(path: &Path, key: &str) -> Option<i64> {
    let value = plist::Value::from_file(path).ok()?;
    let dict = value.as_dictionary()?;
    dict.get(key)?.as_signed_integer()
}

pub fn rotate_status(paths: &Paths) -> Result<()> {
    let palette = load_palette(paths)?;
    let last = read_state(paths);
    let running = if rotation_running() { "运行中" } else { "未运行" };
    let interval = plist_integer(&paths.rotate_plist, "StartInterval").unwrap_or(ROTATE_SECONDS);
    println!("自动轮换: {running}");
    println!("间隔: {interval} 秒");
    if last >= 0 && !palette.is_empty() {
        let entry = &palette[(last as usize) % palette.len()];
        println!("上次: {} ({})", entry.name, entry.hex);
    } else {
        println!("上次: 尚未轮换");
    }
    if !palette.is_empty() {
        println!("下一色: 随机（共 {} 色）", palette.len());
    }
    let current = current_cape();
    println!("当前生效: {}", if current.is_empty() { "系统原版" } else { &current });
    Ok(())
}

pub fn rotate_interval(paths: &Paths, seconds: i64) -> Result<()> {
    persist_rotate_interval(paths, seconds)?;
    if rotation_running() {
        let _ = Command::new("launchctl")
            .args(["unload", &paths.rotate_plist.to_string_lossy()])
            .output();
        let _ = Command::new("launchctl")
            .args(["load", "-w", &paths.rotate_plist.to_string_lossy()])
            .output();
    }
    println!("轮换间隔已改为: {seconds} 秒");
    Ok(())
}

fn arrow_png(path: &Path) -> Result<Vec<u8>> {
    let value = plist::Value::from_file(path)
        .with_context(|| format!("读取 cape 失败: {}", path.display()))?;
    let dict = value
        .as_dictionary()
        .ok_or_else(|| anyhow!("cape 不是字典"))?;
    let cursors = dict
        .get("Cursors")
        .and_then(|value| value.as_dictionary())
        .ok_or_else(|| anyhow!("cape 缺少 Cursors"))?;
    let arrow = cursors
        .get("com.apple.coregraphics.Arrow")
        .and_then(|value| value.as_dictionary())
        .ok_or_else(|| anyhow!("cape 缺少 Arrow 光标"))?;
    let reps = arrow
        .get("Representations")
        .and_then(|value| value.as_array())
        .ok_or_else(|| anyhow!("cape 缺少 Representations"))?;
    let data = reps
        .get(1)
        .or_else(|| reps.get(0))
        .and_then(|value| value.as_data())
        .ok_or_else(|| anyhow!("Arrow 没有 PNG 数据"))?;
    Ok(data.to_vec())
}

pub fn generate_previews(paths: &Paths) -> Result<usize> {
    let palette = load_palette(paths)?;
    fs::create_dir_all(&paths.preview_dir)?;
    let mut count = 0;
    let mut light_tiles = Vec::new();
    for entry in &palette {
        for theme in ["light", "dark"] {
            let cape = paths.rotate_cape(&entry.slug, theme);
            let png = arrow_png(&cape)?;
            let source = image::load_from_memory(&png)
                .with_context(|| format!("解码 Arrow PNG 失败: {}", cape.display()))?
                .to_rgba8();
            let (width, height) = source.dimensions();
            let mut min_x = width;
            let mut min_y = height;
            let mut max_x = 0;
            let mut max_y = 0;
            for (x, y, pixel) in source.enumerate_pixels() {
                if pixel[3] > 0 {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x + 1);
                    max_y = max_y.max(y + 1);
                }
            }
            let cropped = if min_x < max_x && min_y < max_y {
                image::imageops::crop_imm(&source, min_x, min_y, max_x - min_x, max_y - min_y)
                    .to_image()
            } else {
                source
            };
            let resized = image::imageops::resize(&cropped, 36, 36, FilterType::Lanczos3);
            let mut canvas = RgbaImage::new(40, 40);
            let x = ((40 - resized.width()) / 2) as i64;
            let y = ((40 - resized.height()) / 2) as i64;
            image::imageops::overlay(&mut canvas, &resized, x, y);
            canvas.save(paths.preview_dir.join(format!("{}.{}.png", entry.slug, theme)))?;
            if theme == "light" {
                light_tiles.push(canvas);
            }
            count += 1;
        }
    }

    // Contact sheet used by the menu's "打开 N 色预览" item.
    let columns = 6usize;
    let rows = light_tiles.len().div_ceil(columns).max(1);
    let mut sheet = RgbaImage::new((columns * 40) as u32, (rows * 40) as u32);
    for (index, tile) in light_tiles.iter().enumerate() {
        let x = ((index % columns) * 40) as i64;
        let y = ((index / columns) * 40) as i64;
        image::imageops::overlay(&mut sheet, tile, x, y);
    }
    sheet.save(
        paths
            .preview_dir
            .join(format!("cursor-palette-{}.png", palette.len())),
    )?;

    println!("generated {count} cursor previews in {}", paths.preview_dir.display());
    Ok(count)
}


// ---------- 按前台 App 换色 ----------

#[derive(Debug, Clone, Deserialize)]
pub struct AppRule {
    pub bundle: String,
    pub color: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AppRules {
    #[serde(default)]
    pub enabled: bool,
    /// 前台 App 没有匹配规则时是否回落到某个颜色（留空 = 不动）
    #[serde(default)]
    pub fallback: Option<String>,
    #[serde(default)]
    pub rules: Vec<AppRule>,
}

pub const DEFAULT_APP_RULES: &str = r#"{
  "enabled": true,
  "fallback": null,
  "rules": [
    { "bundle": "com.openai.codex",              "color": "lavender",  "note": "Codex → 薰衣草" },
    { "bundle": "com.deepseek.dsh",              "color": "grape",     "note": "DeepSeek Harness → 葡萄紫" },
    { "bundle": "com.microsoft.VSCode",          "color": "lavender",  "note": "VS Code → 薰衣草" },
    { "bundle": "com.apple.dt.Xcode",            "color": "grape",     "note": "Xcode → 葡萄紫" },
    { "bundle": "md.obsidian",                   "color": "taro",      "note": "Obsidian → 香芋紫" },
    { "bundle": "com.apple.Terminal",            "color": "matcha",    "note": "终端 → 抹茶绿" },
    { "bundle": "com.googlecode.iterm2",         "color": "matcha",    "note": "iTerm → 抹茶绿" },
    { "bundle": "com.google.Chrome",             "color": "sky-blue",  "note": "Chrome → 天空蓝" },
    { "bundle": "com.apple.Safari",              "color": "sky-blue",  "note": "Safari → 天空蓝" },
    { "bundle": "com.tencent.xinWeChat",         "color": "mint",      "note": "微信 → 薄荷绿" },
    { "bundle": "com.tencent.WeWorkMac",         "color": "celadon",   "note": "企业微信 → 青瓷" },
    { "bundle": "com.workbuddy.workbuddy-ai",    "color": "ice-blue",  "note": "WorkBuddy → 冰蓝" },
    { "bundle": "com.docker.docker",             "color": "lake-blue", "note": "Docker → 湖蓝" },
    { "bundle": "com.apple.finder",              "color": "white",     "note": "访达 → 白色" },
    { "bundle": "com.apple.Notes",               "color": "cream",     "note": "备忘录 → 奶油" },
    { "bundle": "com.apple.iCal",                "color": "apricot",   "note": "日历 → 杏色" },
    { "bundle": "com.apple.mail",                "color": "coral",     "note": "邮件 → 珊瑚橙" },
    { "bundle": "org.godotengine.godot",         "color": "jade",      "note": "Godot → 翡翠" }
  ]
}
"#;

pub fn load_app_rules(paths: &Paths) -> Result<AppRules> {
    let file = paths.app_rules();
    if !file.exists() {
        fs::write(&file, DEFAULT_APP_RULES)
            .with_context(|| format!("写入默认规则失败：{}", file.display()))?;
    }
    let text = fs::read_to_string(&file)
        .with_context(|| format!("读取规则失败：{}", file.display()))?;
    serde_json::from_str(&text).with_context(|| format!("解析规则失败：{}", file.display()))
}

#[cfg(target_os = "macos")]
pub fn frontmost_bundle() -> Option<String> {
    use objc2_app_kit::NSWorkspace;
    let workspace = unsafe { NSWorkspace::sharedWorkspace() };
    let app = unsafe { workspace.frontmostApplication() }?;
    let bundle = unsafe { app.bundleIdentifier() }?;
    Some(bundle.to_string())
}

#[cfg(not(target_os = "macos"))]
pub fn frontmost_bundle() -> Option<String> {
    None
}

/// 按前台 App 决定用哪个颜色；返回 Some(slug) 表示需要切换
pub fn color_for_frontmost(paths: &Paths) -> Option<String> {
    let rules = load_app_rules(paths).ok()?;
    if !rules.enabled {
        return None;
    }
    let bundle = frontmost_bundle()?;
    if let Some(rule) = rules.rules.iter().find(|rule| rule.bundle == bundle) {
        return Some(rule.color.clone());
    }
    rules.fallback.clone()
}
