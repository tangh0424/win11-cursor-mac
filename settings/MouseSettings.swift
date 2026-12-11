// 鼠标设置 —— 把「光标颜色」和「点击特效」合成一个面板
//
// 一个原生窗口，四组设置：
//   1. 颜色：24 个色块，点一下立刻换（走 w11cursor apply）
//   2. 点击特效：14 种 + 随机 + 关闭（走 w11cursor ripple fx）
//   3. 连击聚合：开关
//   4. 光标大小 / 质感：分段控件（走 w11cursor size / style，重建约 1 秒）
//
// 所有改动都通过 ~/.local/bin/w11cursor 落地，和命令行完全一致。

import AppKit

let homeDir = NSHomeDirectory()
let mousecapeDir = "\(homeDir)/Library/Application Support/Mousecape"
let cliPath = "\(homeDir)/.local/bin/w11cursor"

// MARK: - 数据

struct PaletteColor {
    let name: String
    let slug: String
    let hex: String
}

let effectList: [(slug: String, label: String)] = [
    ("ripple", "水面涟漪"),
    ("sonar", "声呐脉冲"),
    ("impact", "砸地面"),
    ("blast", "爆炸"),
    ("lightning", "闪电"),
    ("sparks", "火花"),
    ("confetti", "彩纸屑"),
    ("petals", "花瓣飘散"),
    ("ink", "墨点溅开"),
    ("stars", "星芒"),
    ("web", "蛛网"),
    ("pixel", "像素化"),
    ("gravity", "引力内收"),
    ("rainbow", "彩虹环"),
    ("random", "随机（每次抽一个）"),
    ("off", "关闭特效"),
]

let sizeOptions: [(slug: String, label: String, points: Double)] = [
    ("s", "小 32", 32),
    ("m", "中 40", 40),
    ("l", "大 48", 48),
]

let styleOptions: [(slug: String, label: String, hint: String)] = [
    ("flat", "扁平（原版）", "没有任何滤镜"),
    ("crisp", "锐化", "收紧边缘 + 1px 硬投影"),
    ("shadow", "投影", "向右下偏移的实心黑影，浮起来"),
    ("glow", "发光", "轮廓外一圈同色霓虹光晕"),
    ("bold", "粗边", "描边加粗一圈，更醒目"),
    ("wire", "线框", "主体半透明只留描边"),
    ("metal", "金属", "竖向镀铬反射带"),
    ("bevel", "立体", "柔光 + 落影（偏暗）"),
]

func readFile(_ name: String) -> String {
    (try? String(contentsOfFile: "\(mousecapeDir)/\(name)", encoding: .utf8))?
        .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
}

func loadPalette() -> [PaletteColor] {
    guard let data = try? Data(contentsOf: URL(fileURLWithPath: "\(mousecapeDir)/palette.json")),
          let list = try? JSONSerialization.jsonObject(with: data) as? [[String: Any]] else {
        return []
    }
    return list.compactMap { entry in
        guard let name = entry["name"] as? String,
              let slug = entry["slug"] as? String,
              let hex = entry["hex"] as? String else { return nil }
        return PaletteColor(name: name, slug: slug, hex: hex)
    }
}

func currentSlug() -> String {
    let task = Process()
    task.executableURL = URL(fileURLWithPath: "/usr/bin/defaults")
    task.arguments = ["-currentHost", "read", "com.alexzielenski.Mousecape", "MCAppliedCursor"]
    let pipe = Pipe()
    task.standardOutput = pipe
    try? task.run()
    task.waitUntilExit()
    let cape = String(data: pipe.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8)?
        .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    if let range = cape.range(of: "local.w11cursor.rotate.") {
        return String(cape[range.upperBound...].split(separator: ".").first ?? "")
    }
    if cape.contains("wallpaper") { return "wallpaper" }
    return ""
}

func currentPoints() -> Double {
    let path = "\(mousecapeDir)/capes/local.w11concept.light.cape"
    guard let data = try? Data(contentsOf: URL(fileURLWithPath: path)) else { return 40 }
    guard let plist = try? PropertyListSerialization.propertyList(from: data, format: nil) as? [String: Any],
          let cursors = plist["Cursors"] as? [String: Any],
          let arrow = cursors["com.apple.coregraphics.Arrow"] as? [String: Any],
          let points = arrow["PointsWide"] as? Double else { return 40 }
    return points
}

func hexColor(_ hex: String) -> NSColor? {
    var value = hex.trimmingCharacters(in: .whitespacesAndNewlines)
    if value.hasPrefix("#") { value.removeFirst() }
    guard value.count == 6, let number = UInt32(value, radix: 16) else { return nil }
    return NSColor(srgbRed: CGFloat((number >> 16) & 0xFF) / 255,
                   green: CGFloat((number >> 8) & 0xFF) / 255,
                   blue: CGFloat(number & 0xFF) / 255, alpha: 1)
}

// MARK: - 设置面板

final class SettingsController: NSObject, NSApplicationDelegate {
    var window: NSWindow!
    var statusLabel: NSTextField!
    var colorButtons: [String: NSButton] = [:]
    var effectPopup: NSPopUpButton!
    var comboCheckbox: NSButton!
    var sizeControl: NSSegmentedControl!
    var stylePopup: NSPopUpButton!
    var strengthSlider: NSSlider!
    var strengthLabel: NSTextField!
    let palette = loadPalette()

    func applicationDidFinishLaunching(_ notification: Notification) {
        buildWindow()
        refreshStatus()
        NSApp.activate(ignoringOtherApps: true)
    }

    /// 调试：把关键控件的位置和尺寸写日志，方便不带屏幕也能确认布局没塌
    func dumpLayout() {
        guard let content = window.contentView, let scroll = content.subviews.first as? NSScrollView,
              let stack = scroll.documentView as? NSStackView else { return }
        var lines = ["scroll=\(scroll.frame) docStack=\(stack.frame) 需要高度=\(stack.fittingSize)"]
        if let first = colorButtons.values.first { lines.append("首个色块 \(first.frame)") }
        lines.append("特效下拉 \(effectPopup.frame)")
        lines.append("连击勾选 \(comboCheckbox.frame)")
        lines.append("大小分段 \(sizeControl.frame)")
        lines.append("质感下拉 \(stylePopup.frame) 强度滑条 \(strengthSlider.frame)")
        lines.append("状态行 \(statusLabel.frame)")
        FileHandle.standardError.write((lines.joined(separator: "\n") + "\n").data(using: .utf8)!)
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    // MARK: 界面

    private func buildWindow() {
        let width: CGFloat = 460
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: width, height: 700),
                          styleMask: [.titled, .closable, .miniaturizable],
                          backing: .buffered, defer: false)
        window.title = "鼠标设置"
        window.center()
        window.isReleasedWhenClosed = false

        let content = NSView(frame: NSRect(x: 0, y: 0, width: width, height: 700))
        window.contentView = content

        let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: width, height: 700))
        scroll.hasVerticalScroller = true
        scroll.drawsBackground = false
        scroll.autoresizingMask = [.width, .height]
        content.addSubview(scroll)

        let stack = NSStackView()
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 14
        stack.edgeInsets = NSEdgeInsets(top: 18, left: 18, bottom: 18, right: 18)
        stack.translatesAutoresizingMaskIntoConstraints = false
        scroll.documentView = stack
        stack.widthAnchor.constraint(equalToConstant: width - 4).isActive = true

        stack.addArrangedSubview(sectionTitle("光标颜色"))
        stack.addArrangedSubview(buildColorGrid())

        stack.addArrangedSubview(spacer(6))
        stack.addArrangedSubview(sectionTitle("点击特效"))
        stack.addArrangedSubview(buildEffectRow())
        comboCheckbox = NSButton(checkboxWithTitle: "连击聚合（0.75 秒内连点会逐级变大）",
                                 target: self, action: #selector(comboChanged(_:)))
        comboCheckbox.state = readFile("ripple-combo") == "off" ? .off : .on
        stack.addArrangedSubview(comboCheckbox)

        stack.addArrangedSubview(spacer(6))
        stack.addArrangedSubview(sectionTitle("光标大小"))
        sizeControl = NSSegmentedControl(labels: sizeOptions.map { $0.label },
                                         trackingMode: .selectOne,
                                         target: self, action: #selector(sizeChanged(_:)))
        stack.addArrangedSubview(sizeControl)

        stack.addArrangedSubview(spacer(6))
        stack.addArrangedSubview(sectionTitle("质感"))
        let styleRow = NSStackView()
        styleRow.orientation = .horizontal
        styleRow.spacing = 10
        stylePopup = NSPopUpButton(frame: .zero, pullsDown: false)
        for style in styleOptions {
            stylePopup.addItem(withTitle: style.label)
            stylePopup.lastItem?.toolTip = style.hint
        }
        stylePopup.target = self
        stylePopup.action = #selector(styleChanged(_:))
        stylePopup.widthAnchor.constraint(equalToConstant: 180).isActive = true
        styleRow.addArrangedSubview(stylePopup)
        strengthLabel = NSTextField(labelWithString: "强度 1.0")
        strengthLabel.font = NSFont.systemFont(ofSize: 12)
        styleRow.addArrangedSubview(strengthLabel)
        stack.addArrangedSubview(styleRow)

        strengthSlider = NSSlider(value: 1.0, minValue: 0.4, maxValue: 2.2,
                                  target: self, action: #selector(strengthChanged(_:)))
        strengthSlider.isContinuous = false
        strengthSlider.widthAnchor.constraint(equalToConstant: 380).isActive = true
        stack.addArrangedSubview(strengthSlider)

        stack.addArrangedSubview(spacer(8))
        statusLabel = NSTextField(labelWithString: "")
        statusLabel.font = NSFont.systemFont(ofSize: 12)
        statusLabel.textColor = .secondaryLabelColor
        stack.addArrangedSubview(statusLabel)

        let preview = NSButton(title: "打开 24 色预览图", target: self, action: #selector(openPreview))
        preview.bezelStyle = .rounded
        stack.addArrangedSubview(preview)

        window.setContentSize(NSSize(width: width, height: 700))
        window.makeKeyAndOrderFront(nil)
        syncControls()
        FileHandle.standardError.write("窗口 frame=\(window.frame) content=\(window.contentView?.frame ?? .zero) 色块数=\(colorButtons.count)\n".data(using: .utf8)!)
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.0) { self.dumpLayout() }
    }

    private func sectionTitle(_ text: String) -> NSTextField {
        let label = NSTextField(labelWithString: text)
        label.font = NSFont.systemFont(ofSize: 13, weight: .semibold)
        return label
    }

    private func spacer(_ height: CGFloat) -> NSView {
        let view = NSView()
        view.heightAnchor.constraint(equalToConstant: height).isActive = true
        return view
    }

    private func buildColorGrid() -> NSView {
        let columns = 6
        let rows = (palette.count + columns - 1) / columns
        let rowStack = NSStackView()
        rowStack.orientation = .vertical
        rowStack.alignment = .leading
        rowStack.spacing = 8

        for row in 0..<rows {
            let line = NSStackView()
            line.orientation = .horizontal
            line.spacing = 8
            for column in 0..<columns {
                let index = row * columns + column
                guard index < palette.count else { continue }
                let color = palette[index]
                let button = NSButton(title: "", target: self, action: #selector(colorTapped(_:)))
                button.identifier = NSUserInterfaceItemIdentifier(color.slug)
                button.toolTip = "\(color.name)  \(color.hex)"
                button.isBordered = false
                button.wantsLayer = true
                button.layer?.backgroundColor = (hexColor(color.hex) ?? .gray).cgColor
                button.layer?.cornerRadius = 7
                button.layer?.borderWidth = 0
                button.layer?.borderColor = NSColor.controlAccentColor.cgColor
                button.widthAnchor.constraint(equalToConstant: 60).isActive = true
                button.heightAnchor.constraint(equalToConstant: 34).isActive = true
                colorButtons[color.slug] = button
                line.addArrangedSubview(button)
            }
            rowStack.addArrangedSubview(line)
        }
        return rowStack
    }

    private func buildEffectRow() -> NSView {
        let row = NSStackView()
        row.orientation = .horizontal
        row.spacing = 10
        effectPopup = NSPopUpButton(frame: .zero, pullsDown: false)
        for effect in effectList {
            effectPopup.addItem(withTitle: effect.label)
        }
        effectPopup.target = self
        effectPopup.action = #selector(effectChanged(_:))
        effectPopup.widthAnchor.constraint(equalToConstant: 220).isActive = true
        row.addArrangedSubview(effectPopup)

        let tryButton = NSButton(title: "试一下", target: self, action: #selector(tryEffect))
        tryButton.bezelStyle = .rounded
        row.addArrangedSubview(tryButton)
        return row
    }

    private func syncControls() {
        let slug = currentSlug()
        for (key, button) in colorButtons {
            button.layer?.borderWidth = (key == slug) ? 3 : 0
        }
        let effect = readFile("ripple-effect")
        let effectValue = effect.isEmpty ? "ripple" : effect
        if let index = effectList.firstIndex(where: { $0.slug == effectValue }) {
            effectPopup.selectItem(at: index)
        }
        let points = currentPoints()
        let nearest = sizeOptions.enumerated().min { abs($0.element.points - points) < abs($1.element.points - points) }
        sizeControl.selectedSegment = nearest?.offset ?? 1
        let style = readFile("cursor-style")
        let styleValue = style.isEmpty ? "flat" : style
        stylePopup.selectItem(at: styleOptions.firstIndex { $0.slug == styleValue } ?? 0)
        let strength = Double(readFile("cursor-style-strength")) ?? 1.0
        strengthSlider.doubleValue = min(max(strength, 0.4), 2.2)
        strengthLabel.stringValue = String(format: "强度 %.1f", strengthSlider.doubleValue)
    }

    private func refreshStatus() {
        let slug = currentSlug()
        let name = palette.first { $0.slug == slug }?.name ?? (slug.isEmpty ? "系统默认" : slug)
        let effect = readFile("ripple-effect")
        let effectName = effectList.first { $0.slug == (effect.isEmpty ? "ripple" : effect) }?.label ?? effect
        let combo = readFile("ripple-combo") == "off" ? "关" : "开"
        statusLabel.stringValue = "当前：\(name) · 特效 \(effectName) · 连击\(combo) · \(Int(currentPoints()))pt"
    }

    // MARK: 动作

    private func runCLI(_ arguments: [String], completion: (() -> Void)? = nil) {
        DispatchQueue.global().async {
            let task = Process()
            task.executableURL = URL(fileURLWithPath: cliPath)
            task.arguments = arguments
            let pipe = Pipe()
            task.standardOutput = pipe
            task.standardError = pipe
            try? task.run()
            task.waitUntilExit()
            DispatchQueue.main.async { completion?() }
        }
    }

    @objc private func colorTapped(_ sender: NSButton) {
        guard let slug = sender.identifier?.rawValue else { return }
        runCLI(["apply", slug]) { self.syncControls(); self.refreshStatus() }
    }

    @objc private func effectChanged(_ sender: NSPopUpButton) {
        let slug = effectList[sender.indexOfSelectedItem].slug
        if slug == "off" {
            runCLI(["ripple", "off"]) { self.refreshStatus() }
            return
        }
        runCLI(["ripple", "on"]) { }
        runCLI(["ripple", "fx", slug]) { self.refreshStatus() }
    }

    @objc private func comboChanged(_ sender: NSButton) {
        runCLI(["ripple", "combo", sender.state == .on ? "on" : "off"]) { self.refreshStatus() }
    }

    @objc private func tryEffect() {
        runCLI(["ripple", "test"])
    }

    @objc private func sizeChanged(_ sender: NSSegmentedControl) {
        let size = sizeOptions[sender.selectedSegment]
        window.title = "鼠标设置（重建中…）"
        runCLI(["size", size.slug]) {
            self.window.title = "鼠标设置"
            self.syncControls()
            self.refreshStatus()
        }
    }

    private func applyStyle(_ slug: String, strength: Double) {
        window.title = "鼠标设置（重建中…）"
        runCLI(["style", slug, String(format: "%.1f", strength)]) {
            self.window.title = "鼠标设置"
            self.syncControls()
            self.refreshStatus()
        }
    }

    @objc private func styleChanged(_ sender: NSPopUpButton) {
        applyStyle(styleOptions[sender.indexOfSelectedItem].slug, strength: strengthSlider.doubleValue)
    }

    @objc private func strengthChanged(_ sender: NSSlider) {
        strengthLabel.stringValue = String(format: "强度 %.1f", sender.doubleValue)
        applyStyle(styleOptions[stylePopup.indexOfSelectedItem].slug, strength: sender.doubleValue)
    }

    @objc private func openPreview() {
        let path = "\(mousecapeDir)/cursor-previews/cursor-palette-24.png"
        NSWorkspace.shared.open(URL(fileURLWithPath: path))
    }
}

// MARK: - 启动

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let controller = SettingsController()
app.delegate = controller
app.run()
