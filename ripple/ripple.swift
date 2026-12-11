// ClickRipple —— 点击特效合集
//
// 一个覆盖全屏、点击穿透、置顶的透明窗口，所有特效都用 CAShapeLayer + Core Animation 画，
// GPU 合成，空闲 CPU 为 0。
//
// 触发：全局鼠标点击 / ⌃⌥R（放当前特效）/ ⌃⌥⇧R（切下一个特效）/ kill -USR1
// 选择：~/Library/Application Support/Mousecape/ripple-effect 里写效果名，
//       或命令行 w11cursor ripple fx <名字>

import AppKit
import Carbon.HIToolbox
import QuartzCore
import CoreGraphics

// MARK: - 效果清单

let effectOrder = [
    "ripple",    // 水面涟漪
    "sonar",     // 声呐脉冲
    "impact",    // 砸地面
    "blast",     // 爆炸
    "lightning", // 闪电
    "sparks",    // 火花
    "confetti",  // 彩纸屑
    "petals",    // 花瓣飘散
    "ink",       // 墨点溅开
    "stars",     // 星芒
    "web",       // 蛛网
    "pixel",     // 像素化
    "gravity",   // 引力内收
    "rainbow",   // 彩虹环
]

let fallbackColor = NSColor(srgbRed: 0.72, green: 0.60, blue: 0.95, alpha: 1.0)
let configPath = ("~/Library/Application Support/Mousecape/ripple-effect" as NSString).expandingTildeInPath
let comboConfigPath = ("~/Library/Application Support/Mousecape/ripple-combo" as NSString).expandingTildeInPath
let palettePath = ("~/Library/Application Support/Mousecape/palette.json" as NSString).expandingTildeInPath

func log(_ text: String) {
    let stamp = ISO8601DateFormatter().string(from: Date())
    FileHandle.standardError.write("[\(stamp)] \(text)\n".data(using: .utf8)!)
}

func rand(_ range: ClosedRange<Double>) -> Double { Double.random(in: range) }
func randf(_ range: ClosedRange<CGFloat>) -> CGFloat { CGFloat.random(in: range) }

func currentEffectName() -> String {
    let raw = (try? String(contentsOfFile: configPath, encoding: .utf8))?
        .trimmingCharacters(in: .whitespacesAndNewlines).lowercased() ?? ""
    if raw == "random" { return effectOrder.randomElement() ?? "ripple" }
    return effectOrder.contains(raw) ? raw : "ripple"
}

func cycleEffect() -> String {
    let raw = (try? String(contentsOfFile: configPath, encoding: .utf8))?
        .trimmingCharacters(in: .whitespacesAndNewlines).lowercased() ?? "ripple"
    var next = effectOrder[0]
    if raw == "random" {
        next = effectOrder[0]
    } else if let index = effectOrder.firstIndex(of: raw) {
        next = index + 1 < effectOrder.count ? effectOrder[index + 1] : "random"
    }
    try? next.write(toFile: configPath, atomically: true, encoding: .utf8)
    return next
}

// MARK: - 颜色：跟随当前光标配色

func hexToColor(_ hex: String) -> NSColor? {
    var value = hex.trimmingCharacters(in: .whitespacesAndNewlines)
    if value.hasPrefix("#") { value.removeFirst() }
    guard value.count == 6, let number = UInt32(value, radix: 16) else { return nil }
    return NSColor(srgbRed: CGFloat((number >> 16) & 0xFF) / 255,
                   green: CGFloat((number >> 8) & 0xFF) / 255,
                   blue: CGFloat(number & 0xFF) / 255, alpha: 1)
}

func currentCursorColor() -> NSColor {
    let task = Process()
    task.executableURL = URL(fileURLWithPath: "/usr/bin/defaults")
    task.arguments = ["-currentHost", "read", "com.alexzielenski.Mousecape", "MCAppliedCursor"]
    let pipe = Pipe()
    task.standardOutput = pipe
    try? task.run()
    task.waitUntilExit()
    let cape = String(data: pipe.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8)?
        .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    var slug = ""
    if let range = cape.range(of: "local.w11cursor.rotate.") {
        slug = String(cape[range.upperBound...].split(separator: ".").first ?? "")
    }
    guard !slug.isEmpty,
          let raw = try? Data(contentsOf: URL(fileURLWithPath: palettePath)),
          let list = try? JSONSerialization.jsonObject(with: raw) as? [[String: Any]] else {
        return fallbackColor
    }
    for entry in list where (entry["slug"] as? String) == slug {
        if let hex = entry["hex"] as? String, let color = hexToColor(hex) {
            return color.blended(withFraction: 0.18, of: .white) ?? color
        }
    }
    return fallbackColor
}

// MARK: - 特效引擎

final class EffectLayer {
    let window: NSWindow
    let root: CALayer
    let screen: NSScreen
    /// 连击：0.75 秒内连续点击会累加，power 决定特效的规模
    private var combo = 1
    private var lastTrigger = CACurrentMediaTime()
    private var power: CGFloat = 1

    init() {
        screen = NSScreen.main ?? NSScreen.screens[0]
        let frame = screen.frame
        window = NSWindow(contentRect: frame, styleMask: .borderless, backing: .buffered, defer: false)
        window.isOpaque = false
        window.backgroundColor = .clear
        window.hasShadow = false
        window.ignoresMouseEvents = true
        window.level = NSWindow.Level(rawValue: Int(CGWindowLevelForKey(.screenSaverWindow)))
        window.collectionBehavior = [.canJoinAllSpaces, .stationary, .fullScreenAuxiliary, .ignoresCycle]
        window.animationBehavior = .none
        let content = NSView(frame: frame)
        content.wantsLayer = true
        content.layer = CALayer()
        content.layer?.frame = CGRect(origin: .zero, size: frame.size)
        content.layer?.masksToBounds = false
        window.contentView = content
        root = content.layer!
        window.orderFrontRegardless()
    }

    func localPoint(_ global: CGPoint) -> CGPoint {
        CGPoint(x: global.x - screen.frame.origin.x,
                y: screen.frame.height - (global.y - screen.frame.origin.y))
    }

    func play(at global: CGPoint) {
        let point = localPoint(global)
        let name = currentEffectName()
        let color = currentCursorColor()

        // 连击：0.75 秒内再点一次就升级（可用 w11cursor ripple combo off 关掉）
        let comboEnabled = ((try? String(contentsOfFile: comboConfigPath, encoding: .utf8))?
            .trimmingCharacters(in: .whitespacesAndNewlines).lowercased() ?? "on") != "off"
        let now = CACurrentMediaTime()
        if comboEnabled {
            combo = (now - lastTrigger) < 0.75 ? min(combo + 1, 24) : 1
        } else {
            combo = 1
        }
        lastTrigger = now
        power = comboPower(combo)
        log("play \(name) at \(Int(point.x)),\(Int(point.y)) combo=\(combo) power=\(String(format: "%.2f", power))")

        // 连击提示：把 ×N 浮在光标上方
        if combo >= 2 { showCombo(combo, at: point, color: color) }
        // 高连击的额外爆感
        if power >= 1.35 { extraFlash(at: point, color: color) }
        if power >= 1.7 {
            // 再补一个随机特效，制造"层层叠加"的感觉
            let secondary = effectOrder.randomElement() ?? "sparks"
            let offset = CGPoint(x: point.x + rand(-34...34), y: point.y + rand(-34...34))
            run(effect: secondary, at: offset, color: color)
        }
        run(effect: name, at: point, color: color)
    }

    private func run(effect name: String, at point: CGPoint, color: NSColor) {
        switch name {
        case "sonar": sonar(point, color)
        case "impact": impact(point, color)
        case "blast": blast(point, color)
        case "lightning": lightning(point, color)
        case "sparks": sparks(point, color)
        case "confetti": confetti(point)
        case "petals": petals(point, color)
        case "ink": ink(point, color)
        case "stars": stars(point, color)
        case "web": web(point, color)
        case "pixel": pixel(point, color)
        case "gravity": gravity(point, color)
        case "rainbow": rainbow(point, color)
        default: ripple(point, color)
        }
    }

    private func comboPower(_ combo: Int) -> CGFloat {
        switch combo {
        case 1...2: return 1.0
        case 3...4: return 1.2
        case 5...6: return 1.45
        case 7...9: return 1.7
        case 10...13: return 1.9
        default: return 2.1
        }
    }

    /// 连击数字
    private func showCombo(_ combo: Int, at point: CGPoint, color: NSColor) {
        let text = CATextLayer()
        text.string = "×\(combo)"
        text.fontSize = min(26 + CGFloat(combo) * 1.6, 46)
        text.font = CTFontCreateWithName("HelveticaNeue-Bold" as CFString, text.fontSize, nil)
        text.alignmentMode = .center
        text.foregroundColor = NSColor.white.cgColor
        text.shadowColor = color.cgColor
        text.shadowOpacity = 1.0
        text.shadowRadius = 6
        text.shadowOffset = .zero
        text.bounds = CGRect(x: 0, y: 0, width: 120, height: 60)
        text.position = CGPoint(x: point.x, y: point.y - 44)
        text.opacity = 0
        root.addSublayer(text)

        let rise = CABasicAnimation(keyPath: "position")
        rise.fromValue = NSValue(point: text.position)
        rise.toValue = NSValue(point: CGPoint(x: point.x, y: point.y - 70))
        rise.duration = 0.6
        rise.timingFunction = CAMediaTimingFunction(name: .easeOut)
        text.add(rise, forKey: "rise")
        fade(text, from: 1.0, to: 0, duration: 0.6, removeAfter: 0.7)
    }

    /// 高连击时的一圈白光
    private func extraFlash(at point: CGPoint, color: NSColor) {
        let flash = circle(26, stroke: nil, fill: NSColor.white.withAlphaComponent(0.35).cgColor,
                           width: 0, at: point)
        flash.shadowColor = color.cgColor
        flash.shadowOpacity = 0.9
        flash.shadowRadius = 12
        flash.shadowOffset = .zero
        scale(flash, from: 0.4, to: 2.2, duration: 0.34)
        fade(flash, from: 0.85, to: 0, duration: 0.34)
    }

    // MARK: 1. 水面涟漪

    private func ripple(_ point: CGPoint, _ color: NSColor) {
        for index in 0..<count(3) {
            let radius: CGFloat = 46 * (1.0 + CGFloat(index) * 0.28)
            let ring = circle(radius, stroke: color.withAlphaComponent(0.9).cgColor,
                              width: 3.2 / (1.0 + CGFloat(index) * 0.35), at: point)
            scale(ring, from: 0.18, to: 1.0, duration: 0.62, delay: Double(index) * 0.075)
            fade(ring, from: 0.95, to: 0, duration: 0.62, delay: Double(index) * 0.075)
        }
    }

    // MARK: 2. 声呐脉冲（5 道细环，快节奏）

    private func sonar(_ point: CGPoint, _ color: NSColor) {
        for index in 0..<count(5) {
            let delay = Double(index) * 0.055
            let ring = circle(30, stroke: color.withAlphaComponent(0.85).cgColor,
                              width: 1.4, at: point)
            scale(ring, from: 0.15, to: 1.9, duration: 0.75, delay: delay)
            fade(ring, from: 0.85, to: 0, duration: 0.75, delay: delay)
        }
        let center = circle(5, stroke: nil, fill: color.withAlphaComponent(0.9).cgColor, width: 0, at: point)
        scale(center, from: 1.6, to: 0.2, duration: 0.22)
        fade(center, from: 1.0, to: 0, duration: 0.22)
    }

    // MARK: 3. 砸地面

    private func impact(_ point: CGPoint, _ color: NSColor) {
        let flash = circle(16, stroke: nil, fill: NSColor.white.withAlphaComponent(0.95).cgColor,
                           width: 0, at: point)
        scale(flash, from: 1.35, to: 0.15, duration: 0.16)
        fade(flash, from: 1.0, to: 0, duration: 0.16)

        for (index, spec) in [(0, (0.34, CGFloat(2.1), CGFloat(5.0))),
                              (1, (0.52, CGFloat(2.8), CGFloat(3.0)))] {
            let ring = circle(34, stroke: color.withAlphaComponent(0.85).cgColor,
                              width: spec.2, at: point)
            ring.shadowColor = color.cgColor
            ring.shadowOpacity = 0.8
            ring.shadowRadius = 6
            ring.shadowOffset = .zero
            scale(ring, from: 0.22, to: spec.1, duration: spec.0, delay: Double(index) * 0.05)
            fade(ring, from: 0.9, to: 0, duration: spec.0, delay: Double(index) * 0.05)
        }

        // 地面裂纹
        for index in 0..<count(6) {
            let path = CGMutablePath()
            path.move(to: point)
            var x = point.x, y = point.y
            var heading = Double(index) / 6.0 * 2 * .pi + rand(-0.18...0.18)
            var travelled = 0.0
            while travelled < rand(22...46) {
                let step = rand(6...13)
                heading += rand(-0.5...0.5)
                x += CGFloat(cos(heading) * step)
                y += CGFloat(sin(heading) * step)
                travelled += step
                path.addLine(to: CGPoint(x: x, y: y))
            }
            let crack = stroked(path, color: color.withAlphaComponent(0.95).cgColor, width: 1.6)
            fade(crack, from: 0.95, to: 0, duration: 0.42, delay: 0.04, removeAfter: 0.55)
        }

        // 碎块飞散
        for index in 0..<count(12) {
            let angle = Double(index) / Double(max(1, count(12))) * 2 * .pi + rand(-0.15...0.15)
            let distance = rand(38...86)
            let size = randf(CGFloat(2.5)...CGFloat(5.5))
            let piece = CAShapeLayer()
            piece.path = CGPath(rect: CGRect(x: -size / 2, y: -size / 2, width: size, height: size),
                                transform: nil)
            piece.fillColor = color.withAlphaComponent(0.9).cgColor
            piece.position = point
            piece.opacity = 0
            root.addSublayer(piece)
            let move = CABasicAnimation(keyPath: "position")
            move.fromValue = NSValue(point: point)
            move.toValue = NSValue(point: CGPoint(x: point.x + CGFloat(cos(angle) * distance),
                                                  y: point.y + CGFloat(sin(angle) * distance) + 14))
            move.duration = 0.45
            move.timingFunction = CAMediaTimingFunction(name: .easeOut)
            let spin = CABasicAnimation(keyPath: "transform.rotation.z")
            spin.fromValue = 0
            spin.toValue = rand(-3.2...3.2)
            spin.duration = 0.45
            piece.add(move, forKey: "move")
            piece.add(spin, forKey: "spin")
            fade(piece, from: 1.0, to: 0, duration: 0.45, removeAfter: 0.6)
        }
    }

    // MARK: 4. 爆炸（火球 + 烟圈 + 火星）

    private func blast(_ point: CGPoint, _ color: NSColor) {
        let fire = NSColor(srgbRed: 1.0, green: 0.62, blue: 0.28, alpha: 1)
        let core = circle(20, stroke: nil, fill: NSColor.white.withAlphaComponent(0.95).cgColor,
                          width: 0, at: point)
        scale(core, from: 1.2, to: 0.1, duration: 0.14)
        fade(core, from: 1.0, to: 0, duration: 0.14)

        let ball = circle(30, stroke: nil, fill: fire.withAlphaComponent(0.75).cgColor, width: 0, at: point)
        ball.shadowColor = fire.cgColor
        ball.shadowOpacity = 1.0
        ball.shadowRadius = 12
        ball.shadowOffset = .zero
        scale(ball, from: 0.25, to: 1.6, duration: 0.42)
        fade(ball, from: 0.95, to: 0, duration: 0.42)

        // 烟圈：几道灰白环，慢一点
        for index in 0..<3 {
            let smoke = circle(24, stroke: NSColor(white: 0.92, alpha: 0.5).cgColor,
                               width: 6 - CGFloat(index), at: point)
            scale(smoke, from: 0.4, to: 2.4 + CGFloat(index) * 0.5,
                  duration: 0.9, delay: Double(index) * 0.08)
            fade(smoke, from: 0.55, to: 0, duration: 0.9, delay: Double(index) * 0.08)
        }

        // 火星
        for index in 0..<count(14) {
            let angle = Double(index) / Double(max(1, count(14))) * 2 * .pi + rand(-0.2...0.2)
            let distance = rand(50...130)
            let dot = circle(randf(CGFloat(1.2)...CGFloat(2.6)), stroke: nil,
                             fill: fire.withAlphaComponent(0.95).cgColor, width: 0, at: point)
            dot.shadowColor = fire.cgColor
            dot.shadowOpacity = 0.9
            dot.shadowRadius = 4
            dot.shadowOffset = .zero
            let move = CABasicAnimation(keyPath: "position")
            move.fromValue = NSValue(point: point)
            move.toValue = NSValue(point: CGPoint(x: point.x + CGFloat(cos(angle) * distance),
                                                  y: point.y + CGFloat(sin(angle) * distance) + 24))
            move.duration = rand(0.45...0.7)
            move.timingFunction = CAMediaTimingFunction(name: .easeOut)
            dot.add(move, forKey: "move")
            fade(dot, from: 1.0, to: 0, duration: move.duration, removeAfter: move.duration + 0.1)
        }
    }

    // MARK: 5. 闪电

    private func lightning(_ point: CGPoint, _ color: NSColor) {
        let branches = Int.random(in: 2...3)
        for index in 0..<branches {
            let angle = Double(index) / Double(branches) * 2 * .pi + rand(0...1.2)
            let bolt = stroked(jagged(from: point, angle: angle, length: rand(90...190), jitter: 0.55),
                               color: NSColor.white.cgColor, width: 2.0)
            bolt.shadowColor = color.cgColor
            bolt.shadowOpacity = 1.0
            bolt.shadowRadius = 7
            bolt.shadowOffset = .zero
            flicker(bolt, delay: Double(index) * 0.04)

            let forkStart = CGPoint(x: point.x + CGFloat(cos(angle) * 40),
                                    y: point.y + CGFloat(sin(angle) * 40))
            let fork = stroked(jagged(from: forkStart, angle: angle + rand(-1.1...1.1),
                                      length: rand(40...80), jitter: 0.7),
                               color: NSColor.white.withAlphaComponent(0.85).cgColor, width: 1.2)
            fork.shadowColor = color.cgColor
            fork.shadowOpacity = 0.8
            fork.shadowRadius = 5
            fork.shadowOffset = .zero
            flicker(fork, delay: 0.05 + Double(index) * 0.04)
        }
        let glow = circle(26, stroke: nil, fill: color.withAlphaComponent(0.5).cgColor, width: 0, at: point)
        glow.shadowColor = color.cgColor
        glow.shadowOpacity = 0.9
        glow.shadowRadius = 10
        glow.shadowOffset = .zero
        scale(glow, from: 0.3, to: 1.5, duration: 0.45)
        fade(glow, from: 0.9, to: 0, duration: 0.45)
    }

    // MARK: 6. 火花

    private func sparks(_ point: CGPoint, _ color: NSColor) {
        for index in 0..<count(18) {
            let angle = Double(index) / Double(max(1, count(18))) * 2 * .pi + rand(-0.12...0.12)
            let distance = rand(40...110)
            let bright = index % 3 == 0 ? NSColor.white : color
            let dot = circle(randf(CGFloat(1.4)...CGFloat(3.2)), stroke: nil,
                             fill: bright.withAlphaComponent(0.95).cgColor, width: 0, at: point)
            dot.shadowColor = color.cgColor
            dot.shadowOpacity = 0.9
            dot.shadowRadius = 4
            dot.shadowOffset = .zero
            let move = CABasicAnimation(keyPath: "position")
            move.fromValue = NSValue(point: point)
            move.toValue = NSValue(point: CGPoint(x: point.x + CGFloat(cos(angle) * distance),
                                                  y: point.y + CGFloat(sin(angle) * distance) + 18))
            move.duration = rand(0.5...0.75)
            move.timingFunction = CAMediaTimingFunction(name: .easeOut)
            dot.add(move, forKey: "move")
            fade(dot, from: 1.0, to: 0, duration: move.duration, removeAfter: move.duration + 0.1)
        }
        let ring = circle(30, stroke: color.withAlphaComponent(0.7).cgColor, width: 1.6, at: point)
        scale(ring, from: 0.2, to: 1.4, duration: 0.4)
        fade(ring, from: 0.8, to: 0, duration: 0.4)
    }

    // MARK: 7. 彩纸屑

    private func confetti(_ point: CGPoint) {
        let palette: [NSColor] = [
            NSColor(srgbRed: 1.00, green: 0.42, blue: 0.42, alpha: 1),
            NSColor(srgbRed: 1.00, green: 0.72, blue: 0.30, alpha: 1),
            NSColor(srgbRed: 1.00, green: 0.90, blue: 0.40, alpha: 1),
            NSColor(srgbRed: 0.42, green: 0.86, blue: 0.52, alpha: 1),
            NSColor(srgbRed: 0.36, green: 0.68, blue: 1.00, alpha: 1),
            NSColor(srgbRed: 0.72, green: 0.56, blue: 1.00, alpha: 1),
        ]
        for index in 0..<count(22) {
            let color = palette[index % palette.count]
            let width = randf(CGFloat(3)...CGFloat(7))
            let height = randf(CGFloat(5)...CGFloat(11))
            let piece = CAShapeLayer()
            piece.path = CGPath(roundedRect: CGRect(x: -width / 2, y: -height / 2,
                                                    width: width, height: height),
                                cornerWidth: 1.2, cornerHeight: 1.2, transform: nil)
            piece.fillColor = color.withAlphaComponent(0.95).cgColor
            piece.position = point
            piece.opacity = 0
            root.addSublayer(piece)
            let angle = rand(0...2 * .pi)
            let distance = rand(30...120)
            let move = CABasicAnimation(keyPath: "position")
            move.fromValue = NSValue(point: point)
            move.toValue = NSValue(point: CGPoint(x: point.x + CGFloat(cos(angle) * distance) * 0.7,
                                                  y: point.y + CGFloat(sin(angle) * distance) + rand(40...90)))
            move.duration = rand(0.7...1.1)
            move.timingFunction = CAMediaTimingFunction(name: .easeOut)
            let spin = CABasicAnimation(keyPath: "transform.rotation.z")
            spin.fromValue = 0
            spin.toValue = rand(-2 * .pi...2 * .pi)
            spin.duration = move.duration
            piece.add(move, forKey: "move")
            piece.add(spin, forKey: "spin")
            fade(piece, from: 1.0, to: 0, duration: move.duration, removeAfter: move.duration + 0.1)
        }
    }

    // MARK: 8. 花瓣飘散

    private func petalPath(width: CGFloat, height: CGFloat) -> CGPath {
        let path = CGMutablePath()
        path.move(to: CGPoint(x: 0, y: -height / 2))
        path.addQuadCurve(to: CGPoint(x: 0, y: height / 2),
                          control: CGPoint(x: width, y: 0))
        path.addQuadCurve(to: CGPoint(x: 0, y: -height / 2),
                          control: CGPoint(x: -width, y: 0))
        path.closeSubpath()
        return path
    }

    private func petals(_ point: CGPoint, _ color: NSColor) {
        let tints: [NSColor] = [color, color.blended(withFraction: 0.35, of: .white) ?? color,
                                color.blended(withFraction: 0.28, of: NSColor(srgbRed: 1.0, green: 0.72, blue: 0.82, alpha: 1)) ?? color]
        for index in 0..<count(14) {
            let width = randf(CGFloat(5)...CGFloat(9))
            let height = randf(CGFloat(8)...CGFloat(14))
            let petal = CAShapeLayer()
            petal.path = petalPath(width: width, height: height)
            petal.fillColor = tints[index % tints.count].withAlphaComponent(0.9).cgColor
            petal.position = point
            petal.opacity = 0
            root.addSublayer(petal)
            let angle = rand(0...2 * .pi)
            let distance = rand(26...90)
            let move = CABasicAnimation(keyPath: "position")
            move.fromValue = NSValue(point: point)
            move.toValue = NSValue(point: CGPoint(x: point.x + CGFloat(cos(angle) * distance),
                                                  y: point.y + CGFloat(sin(angle) * distance) + rand(50...110)))
            move.duration = rand(0.9...1.5)
            move.timingFunction = CAMediaTimingFunction(name: .easeOut)
            let spin = CABasicAnimation(keyPath: "transform.rotation.z")
            spin.fromValue = 0
            spin.toValue = rand(-3...3)
            spin.duration = move.duration
            petal.add(move, forKey: "move")
            petal.add(spin, forKey: "spin")
            fade(petal, from: 0.95, to: 0, duration: move.duration, removeAfter: move.duration + 0.1)
        }
    }

    // MARK: 9. 墨点溅开

    private func inkBlobPath(radius: CGFloat) -> CGPath {
        let path = CGMutablePath()
        let lobes = 9
        for index in 0...lobes {
            let angle = Double(index) / Double(lobes) * 2 * .pi
            let wobble = radius * CGFloat(rand(0.78...1.18))
            let point = CGPoint(x: CGFloat(cos(angle)) * wobble, y: CGFloat(sin(angle)) * wobble)
            if index == 0 { path.move(to: point) } else { path.addLine(to: point) }
        }
        path.closeSubpath()
        return path
    }

    private func ink(_ point: CGPoint, _ color: NSColor) {
        let dark = color.blended(withFraction: 0.55, of: .black) ?? color
        let blob = CAShapeLayer()
        blob.path = inkBlobPath(radius: 26)
        blob.fillColor = dark.withAlphaComponent(0.9).cgColor
        blob.position = point
        blob.opacity = 0
        blob.transform = CATransform3DMakeScale(0.2, 0.2, 1)
        root.addSublayer(blob)
        scale(blob, from: 0.2, to: 1.0, duration: 0.5)
        fade(blob, from: 0.9, to: 0, duration: 0.75, delay: 0.1)

        // 甩出去的小墨点
        for index in 0..<count(10) {
            let angle = rand(0...2 * .pi)
            let distance = rand(28...80)
            let dot = circle(randf(CGFloat(1.5)...CGFloat(4.5)), stroke: nil,
                             fill: dark.withAlphaComponent(0.9).cgColor, width: 0, at: point)
            let move = CABasicAnimation(keyPath: "position")
            move.fromValue = NSValue(point: point)
            move.toValue = NSValue(point: CGPoint(x: point.x + CGFloat(cos(angle) * distance),
                                                  y: point.y + CGFloat(sin(angle) * distance)))
            move.duration = rand(0.4...0.6)
            move.timingFunction = CAMediaTimingFunction(name: .easeOut)
            dot.add(move, forKey: "move")
            fade(dot, from: 0.95, to: 0, duration: move.duration, removeAfter: move.duration + 0.1)
        }
    }

    // MARK: 10. 星芒

    private func starPath(size: CGFloat, waist: CGFloat) -> CGPath {
        let path = CGMutablePath()
        path.move(to: CGPoint(x: 0, y: -size))
        path.addLine(to: CGPoint(x: waist, y: -waist))
        path.addLine(to: CGPoint(x: size, y: 0))
        path.addLine(to: CGPoint(x: waist, y: waist))
        path.addLine(to: CGPoint(x: 0, y: size))
        path.addLine(to: CGPoint(x: -waist, y: waist))
        path.addLine(to: CGPoint(x: -size, y: 0))
        path.addLine(to: CGPoint(x: -waist, y: -waist))
        path.closeSubpath()
        return path
    }

    private func stars(_ point: CGPoint, _ color: NSColor) {
        // 主星芒
        let main = CAShapeLayer()
        main.path = starPath(size: randf(CGFloat(16)...CGFloat(24)), waist: 2.4)
        main.fillColor = NSColor.white.cgColor
        main.shadowColor = color.cgColor
        main.shadowOpacity = 1.0
        main.shadowRadius = 8
        main.shadowOffset = .zero
        main.position = point
        main.opacity = 0
        main.transform = CATransform3DMakeScale(0.2, 0.2, 1)
        root.addSublayer(main)
        scale(main, from: 0.2, to: 1.25, duration: 0.4)
        fade(main, from: 1.0, to: 0, duration: 0.7, delay: 0.1)
        let spin = CABasicAnimation(keyPath: "transform.rotation.z")
        spin.fromValue = 0
        spin.toValue = rand(-0.8...0.8)
        spin.duration = 0.7
        main.add(spin, forKey: "spin")

        // 周围小星星
        for index in 0..<count(8) {
            let angle = rand(0...2 * .pi)
            let distance = rand(30...90)
            let small = CAShapeLayer()
            small.path = starPath(size: randf(CGFloat(3)...CGFloat(7)), waist: 1.0)
            small.fillColor = (index % 2 == 0 ? NSColor.white : color).withAlphaComponent(0.9).cgColor
            small.position = point
            small.opacity = 0
            root.addSublayer(small)
            let move = CABasicAnimation(keyPath: "position")
            move.fromValue = NSValue(point: point)
            move.toValue = NSValue(point: CGPoint(x: point.x + CGFloat(cos(angle) * distance),
                                                  y: point.y + CGFloat(sin(angle) * distance)))
            move.duration = rand(0.5...0.8)
            move.timingFunction = CAMediaTimingFunction(name: .easeOut)
            small.add(move, forKey: "move")
            fade(small, from: 0.95, to: 0, duration: move.duration, removeAfter: move.duration + 0.1)
        }
    }

    // MARK: 11. 蛛网

    private func web(_ point: CGPoint, _ color: NSColor) {
        let spokes = 9
        let length = randf(CGFloat(46)...CGFloat(64))
        for index in 0..<spokes {
            let angle = Double(index) / Double(spokes) * 2 * .pi
            let path = CGMutablePath()
            path.move(to: point)
            path.addLine(to: CGPoint(x: point.x + CGFloat(cos(angle)) * length,
                                     y: point.y + CGFloat(sin(angle)) * length))
            let spoke = stroked(path, color: color.withAlphaComponent(0.85).cgColor, width: 1.1)
            fade(spoke, from: 0.9, to: 0, duration: 0.7, removeAfter: 0.8)
        }
        // 同心蛛网：用多边形近似弧
        for ringIndex in 1...3 {
            let radius = length * CGFloat(ringIndex) / 3.4
            let path = CGMutablePath()
            for index in 0...spokes {
                let angle = Double(index) / Double(spokes) * 2 * .pi
                let sag = radius * CGFloat(rand(0.82...1.0))
                let vertex = CGPoint(x: point.x + CGFloat(cos(angle)) * sag,
                                     y: point.y + CGFloat(sin(angle)) * sag)
                if index == 0 { path.move(to: vertex) } else { path.addLine(to: vertex) }
            }
            path.closeSubpath()
            let ring = stroked(path, color: color.withAlphaComponent(0.7).cgColor, width: 0.9)
            fade(ring, from: 0.8, to: 0, duration: 0.7, delay: Double(ringIndex) * 0.06, removeAfter: 0.9)
        }
        let center = circle(3.4, stroke: nil, fill: color.withAlphaComponent(0.95).cgColor, width: 0, at: point)
        scale(center, from: 1.4, to: 0.4, duration: 0.5)
        fade(center, from: 1.0, to: 0, duration: 0.6)
    }

    // MARK: 12. 像素化

    private func pixel(_ point: CGPoint, _ color: NSColor) {
        for index in 0..<count(30) {
            let size = randf(CGFloat(3)...CGFloat(8))
            let block = CAShapeLayer()
            block.path = CGPath(rect: CGRect(x: -size / 2, y: -size / 2, width: size, height: size),
                                transform: nil)
            let tint = index % 4 == 0 ? NSColor.white : color
            block.fillColor = tint.withAlphaComponent(0.9).cgColor
            block.position = point
            block.opacity = 0
            root.addSublayer(block)
            let angle = rand(0...2 * .pi)
            let distance = rand(24...92)
            let move = CABasicAnimation(keyPath: "position")
            move.fromValue = NSValue(point: point)
            move.toValue = NSValue(point: CGPoint(x: point.x + CGFloat(cos(angle) * distance),
                                                  y: point.y + CGFloat(sin(angle) * distance)))
            let duration = rand(0.35...0.6)
            move.duration = duration
            move.timingFunction = CAMediaTimingFunction(name: .easeOut)
            block.add(move, forKey: "move")
            fade(block, from: 1.0, to: 0, duration: duration, removeAfter: duration + 0.1)
        }
    }

    // MARK: 13. 引力内收

    private func gravity(_ point: CGPoint, _ color: NSColor) {
        for index in 0..<count(16) {
            let angle = rand(0...2 * .pi)
            let startDistance = rand(70...150)
            let start = CGPoint(x: point.x + CGFloat(cos(angle) * startDistance),
                                y: point.y + CGFloat(sin(angle) * startDistance))
            let dot = circle(randf(CGFloat(1.6)...CGFloat(3.4)), stroke: nil,
                             fill: (index % 3 == 0 ? NSColor.white : color).withAlphaComponent(0.95).cgColor,
                             width: 0, at: start)
            dot.shadowColor = color.cgColor
            dot.shadowOpacity = 0.8
            dot.shadowRadius = 4
            dot.shadowOffset = .zero
            let move = CABasicAnimation(keyPath: "position")
            move.fromValue = NSValue(point: start)
            move.toValue = NSValue(point: point)
            let duration = rand(0.5...0.85)
            move.duration = duration
            move.beginTime = CACurrentMediaTime() + rand(0...0.12)
            move.timingFunction = CAMediaTimingFunction(name: .easeIn)
            dot.add(move, forKey: "move")
            fade(dot, from: 0.9, to: 0, duration: duration)
        }
        // 收拢后的爆发
        let flash = circle(9, stroke: nil, fill: NSColor.white.withAlphaComponent(0.9).cgColor,
                           width: 0, at: point)
        scale(flash, from: 0.2, to: 2.2, duration: 0.45, delay: 0.55)
        fade(flash, from: 0.9, to: 0, duration: 0.45, delay: 0.55)
    }

    // MARK: 14. 彩虹环

    private func rainbow(_ point: CGPoint, _ color: NSColor) {
        let base = color.usingColorSpace(.sRGB) ?? color
        let hue0 = base.hueComponent
        for index in 0..<count(6) {
            let hue = (hue0 + CGFloat(index) * 0.06).truncatingRemainder(dividingBy: 1.0)
            let tint = NSColor(hue: hue, saturation: 0.62, brightness: 0.95, alpha: 1)
            let ring = circle(38, stroke: tint.withAlphaComponent(0.85).cgColor, width: 3.0, at: point)
            ring.shadowColor = tint.cgColor
            ring.shadowOpacity = 0.6
            ring.shadowRadius = 5
            ring.shadowOffset = .zero
            scale(ring, from: 0.2, to: 1.0 + CGFloat(index) * 0.16,
                  duration: 0.7, delay: Double(index) * 0.05)
            fade(ring, from: 0.85, to: 0, duration: 0.7, delay: Double(index) * 0.05)
        }
    }

    // MARK: - 通用件

    /// 连击时粒子数量跟着涨
    private func count(_ base: Int) -> Int {
        Int((Double(base) * Double(min(power, 1.9))).rounded())
    }

    private func circle(_ radius: CGFloat, stroke: CGColor?, fill: CGColor? = NSColor.clear.cgColor,
                        width: CGFloat, at point: CGPoint) -> CAShapeLayer {
        let radius = radius * min(power, 1.8)
        let layer = CAShapeLayer()
        layer.path = CGPath(ellipseIn: CGRect(x: -radius, y: -radius, width: radius * 2, height: radius * 2),
                            transform: nil)
        layer.fillColor = fill
        layer.strokeColor = stroke
        layer.lineWidth = width
        layer.opacity = 0
        layer.position = point
        layer.transform = CATransform3DMakeScale(0.18, 0.18, 1)
        root.addSublayer(layer)
        return layer
    }

    private func stroked(_ path: CGPath, color: CGColor, width: CGFloat) -> CAShapeLayer {
        let layer = CAShapeLayer()
        layer.path = path
        layer.fillColor = NSColor.clear.cgColor
        layer.strokeColor = color
        layer.lineWidth = width
        layer.lineCap = .round
        layer.lineJoin = .round
        layer.opacity = 0
        root.addSublayer(layer)
        return layer
    }

    private func scale(_ layer: CALayer, from: CGFloat, to: CGFloat,
                       duration: CFTimeInterval, delay: CFTimeInterval = 0) {
        let animation = CABasicAnimation(keyPath: "transform.scale")
        animation.fromValue = from
        animation.toValue = to
        animation.duration = duration
        animation.beginTime = CACurrentMediaTime() + delay
        animation.timingFunction = CAMediaTimingFunction(name: .easeOut)
        animation.fillMode = .backwards
        layer.add(animation, forKey: "scale")
        DispatchQueue.main.asyncAfter(deadline: .now() + delay + duration + 0.08) {
            layer.removeFromSuperlayer()
        }
    }

    private func fade(_ layer: CALayer, from: CGFloat, to: CGFloat, duration: CFTimeInterval,
                      delay: CFTimeInterval = 0, removeAfter: CFTimeInterval? = nil) {
        let animation = CABasicAnimation(keyPath: "opacity")
        animation.fromValue = from
        animation.toValue = to
        animation.duration = duration
        animation.beginTime = CACurrentMediaTime() + delay
        animation.timingFunction = CAMediaTimingFunction(name: .easeOut)
        animation.fillMode = .backwards
        layer.add(animation, forKey: "fade")
        if let removeAfter {
            DispatchQueue.main.asyncAfter(deadline: .now() + removeAfter + 0.05) {
                layer.removeFromSuperlayer()
            }
        }
    }

    private func flicker(_ layer: CALayer, delay: Double) {
        let flash = CAKeyframeAnimation(keyPath: "opacity")
        flash.values = [0.0, 1.0, 0.15, 1.0, 0.0]
        flash.keyTimes = [0.0, 0.18, 0.35, 0.55, 1.0]
        flash.duration = 0.42
        flash.beginTime = CACurrentMediaTime() + delay
        flash.fillMode = .backwards
        layer.add(flash, forKey: "flicker")
        DispatchQueue.main.asyncAfter(deadline: .now() + delay + 0.55) {
            layer.removeFromSuperlayer()
        }
    }

    private func jagged(from start: CGPoint, angle: Double, length: Double, jitter: Double) -> CGPath {
        let path = CGMutablePath()
        path.move(to: start)
        var x = start.x, y = start.y
        var travelled = 0.0
        var heading = angle
        while travelled < length {
            let step = rand(10...22)
            heading += rand(-jitter...jitter)
            x += CGFloat(cos(heading) * step)
            y += CGFloat(sin(heading) * step)
            travelled += step
            path.addLine(to: CGPoint(x: x, y: y))
        }
        return path
    }
}

// MARK: - 全局点击监听

final class ClickWatcher {
    var monitor: Any?
    let effects: EffectLayer

    init(effects: EffectLayer) {
        self.effects = effects
        let mask: NSEvent.EventTypeMask = [.leftMouseDown, .rightMouseDown, .otherMouseDown]
        monitor = NSEvent.addGlobalMonitorForEvents(matching: mask) { [weak self] _ in
            self?.effects.play(at: NSEvent.mouseLocation.flipped())
        }
        log(monitor == nil ? "全局点击监听未装上" : "全局点击监听已就绪")
    }
}

extension CGPoint {
    func flipped() -> CGPoint {
        guard let screen = NSScreen.main else { return self }
        return CGPoint(x: x, y: screen.frame.height - y)
    }
}

// MARK: - 热键

var playHandler: (() -> Void)?
var cycleHandler: (() -> Void)?

func registerHotkeys() {
    var eventType = EventTypeSpec(eventClass: OSType(kEventClassKeyboard),
                                  eventKind: UInt32(kEventHotKeyPressed))
    InstallEventHandler(GetApplicationEventTarget(), { _, event, _ in
        var hotkeyID = EventHotKeyID(signature: 0, id: 0)
        GetEventParameter(event, EventParamName(kEventParamDirectObject),
                          EventParamType(typeEventHotKeyID), nil,
                          MemoryLayout<EventHotKeyID>.size, nil, &hotkeyID)
        DispatchQueue.main.async {
            if hotkeyID.id == 2 { cycleHandler?() } else { playHandler?() }
        }
        return noErr
    }, 1, &eventType, nil, nil)

    for (id, modifiers) in [(UInt32(1), UInt32(controlKey | optionKey)),
                            (UInt32(2), UInt32(controlKey | optionKey | shiftKey))] {
        var ref: EventHotKeyRef?
        let status = RegisterEventHotKey(0x0F, modifiers,
                                         EventHotKeyID(signature: OSType(0x5250_4C31), id: id),
                                         GetApplicationEventTarget(), 0, &ref)
        log(status == noErr ? "热键 id=\(id) 已注册" : "热键 id=\(id) 注册失败 \(status)")
    }
}

// MARK: - 启动

final class Delegate: NSObject, NSApplicationDelegate {
    var effects: EffectLayer!
    var watcher: ClickWatcher!

    func applicationDidFinishLaunching(_ notification: Notification) {
        effects = EffectLayer()
        watcher = ClickWatcher(effects: effects)
        registerHotkeys()
        playHandler = { [weak self] in
            self?.effects.play(at: CGEvent(source: nil)?.location ?? .zero)
        }
        cycleHandler = {
            let next = cycleEffect()
            log("切换到效果：\(next)")
            let task = Process()
            task.executableURL = URL(fileURLWithPath: "/usr/bin/osascript")
            task.arguments = ["-e", "display notification \"当前效果：\(next)\" with title \"点击特效\""]
            try? task.run()
        }
        signal(SIGUSR1, SIG_IGN)
        let source = DispatchSource.makeSignalSource(signal: SIGUSR1, queue: .main)
        source.setEventHandler { [weak self] in
            self?.effects.play(at: CGEvent(source: nil)?.location ?? .zero)
        }
        source.resume()
        signalSource = source
        log("ClickRipple 已启动（pid \(ProcessInfo.processInfo.processIdentifier)），效果=\(currentEffectName())")
    }
}

var signalSource: DispatchSourceSignal?

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let delegate = Delegate()
app.delegate = delegate
app.run()
