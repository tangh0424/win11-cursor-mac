# 本分支加了什么（相对 upstream main）

一组围绕「鼠标」的本地增强：光标配色控制、点击特效、质感、大小、按 App 换色、壁纸取色。
所有改动都只读 Mousecape 目录与系统设置，不修改第三方素材。

## 一、Rust 主程序（`w11cursor`）

| 新增 | 位置 | 说明 |
|---|---|---|
| 全局热键 | `src/hotkey.rs` | Carbon `RegisterEventHotKey`，⌃⌥C 换下一色、⌃⌥⇧B 开关自动轮换。不需要辅助功能权限 |
| 按前台 App 换色 | `src/core.rs` + `src/menu.rs` | 读 `app-colors.json` 的 bundle→颜色映射，1.2 秒轮询前台 App，同色不重复 apply，切换有 2 秒去抖 |
| 壁纸主色 | `src/wallpaper.rs` | 解析 `com.apple.wallpaper` 索引（含 aerial 的 assetID 兜底）→ `sips` 转码 → 加权主色 → 收敛色域 → 生成黑边/白边两套 cape |
| 三档大小 | `src/size.rs` | `size s/m/l`（32/40/48pt），以 32pt 原始 cape 为基准等比缩放位图、逻辑尺寸与热点 |
| 质感 | `src/bevel.rs` `src/crisp.rs` `src/metal.rs` `src/fx.rs` | `style` 命令切换 8 种：flat / crisp / shadow / glow / bold / wire / metal / bevel |
| 随机描边 | `src/core.rs` | `random_appearance()`：每次换色随机挑黑边或白边那套，不再跟随系统明暗 |
| 菜单栏色块图标 | `src/menu.rs` | 用当前颜色画圆角色块当状态栏图标（原版 SF Symbol 模板在深色菜单栏下不可见） |

新增 CLI：

```bash
w11cursor apply <slug|white|dark|off|wallpaper>
w11cursor size s|m|l
w11cursor style <flat|crisp|shadow|glow|bold|wire|metal|bevel> [强度]
w11cursor wallpaper [图片路径] [--apply]
w11cursor appwatch on|off|list|test|edit|path
```

## 二、Swift 辅助程序（不进 Rust 构建）

### `ripple/ripple.swift` —— 点击特效

覆盖全屏、点击穿透、置顶（screenSaver 级）的透明窗口，用 `CAShapeLayer` + Core Animation
绘制 14 种特效：

`ripple` 水波 · `sonar` 声呐 · `impact` 砸地 · `blast` 爆炸 · `lightning` 闪电 ·
`sparks` 火花 · `confetti` 彩纸 · `petals` 花瓣 · `ink` 墨溅 · `stars` 星芒 ·
`web` 蛛网 · `pixel` 像素 · `gravity` 引力 · `rainbow` 彩虹

- 主色跟随当前光标配色（读 `palette.json` + `MCAppliedCursor`）
- **连击聚合**：0.75 秒内连续点击逐级升级（×1.0 → ×1.9），≥3 级加白光、≥5 级叠加一层随机特效
- 触发：全局鼠标点击 / `⌃⌥R`（放一次）/ `⌃⌥⇧R`（切下一个）

构建：

```bash
swiftc -O ripple/ripple.swift -framework Cocoa -framework Carbon -framework QuartzCore -o ripple/ripple
```

### `settings/MouseSettings.swift` —— 统一设置面板

一个原生窗口把鼠标相关设置收在一起：24 色色块、点击特效下拉、连击开关、
光标大小分段、质感下拉 + 强度滑条。所有操作都调用上面的 `w11cursor` CLI，与终端状态一致。

构建：

```bash
swiftc -O settings/MouseSettings.swift -framework Cocoa -o settings/MouseSettings
```

## 三、安装/运行（本机）

```bash
cargo build --release
cp target/release/w11cursor ~/.local/bin/w11cursor
w11cursor palette          # 从 base cape 生成 24 色 × 2 = 48 个 cape
w11cursor ripple on        # 装 LaunchAgent 启动点击特效
```

## 说明

本仓库不包含任何第三方光标美术资源（`.cape`/`.cur`/`.ani`），
这些文件均由使用者自行从原作者处获取后本地生成；`.gitignore` 已排除它们。
