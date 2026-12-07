// Draws the app icon: swift scripts/make-icon.swift app/Resources/AppIcon.icns
import AppKit

let output = CommandLine.arguments.dropFirst().first ?? "AppIcon.icns"
let iconset = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("ReviewDesk-\(getpid()).iconset")
try? FileManager.default.createDirectory(at: iconset, withIntermediateDirectories: true)

func draw(size: CGFloat) -> Data {
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(size), pixelsHigh: Int(size),
                               bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                               colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    let scale = size / 1024
    // macOS icon grid: an 824-point body centred in a 1024 canvas.
    let body = NSRect(x: 100 * scale, y: 100 * scale, width: 824 * scale, height: 824 * scale)
    let shape = NSBezierPath(roundedRect: body, xRadius: 185 * scale, yRadius: 185 * scale)
    NSGraphicsContext.saveGraphicsState()
    let shadow = NSShadow()
    shadow.shadowColor = NSColor.black.withAlphaComponent(0.25)
    shadow.shadowOffset = NSSize(width: 0, height: -10 * scale)
    shadow.shadowBlurRadius = 24 * scale
    shadow.set()
    NSColor(srgbRed: 0.40, green: 0.28, blue: 0.76, alpha: 1).setFill()
    shape.fill()
    NSGraphicsContext.restoreGraphicsState()
    NSGradient(colors: [NSColor(srgbRed: 0.53, green: 0.40, blue: 0.88, alpha: 1),
                        NSColor(srgbRed: 0.33, green: 0.21, blue: 0.67, alpha: 1)])!
        .draw(in: shape, angle: -90)
    // A sheet of paper with diff lines and a check.
    let sheet = NSRect(x: 292 * scale, y: 230 * scale, width: 440 * scale, height: 560 * scale)
    NSColor.white.setFill()
    NSBezierPath(roundedRect: sheet, xRadius: 44 * scale, yRadius: 44 * scale).fill()
    let lines: [(CGFloat, CGFloat, NSColor)] = [
        (650, 260, NSColor(srgbRed: 0.85, green: 0.82, blue: 0.93, alpha: 1)),
        (580, 300, NSColor(srgbRed: 0.36, green: 0.70, blue: 0.52, alpha: 1)),
        (510, 220, NSColor(srgbRed: 0.36, green: 0.70, blue: 0.52, alpha: 1)),
        (440, 280, NSColor(srgbRed: 0.85, green: 0.82, blue: 0.93, alpha: 1)),
    ]
    for (y, width, color) in lines {
        color.setFill()
        NSBezierPath(roundedRect: NSRect(x: 352 * scale, y: y * scale, width: width * scale, height: 34 * scale),
                     xRadius: 17 * scale, yRadius: 17 * scale).fill()
    }
    let badge = NSRect(x: 560 * scale, y: 170 * scale, width: 250 * scale, height: 250 * scale)
    NSColor(srgbRed: 0.14, green: 0.47, blue: 0.31, alpha: 1).setFill()
    NSBezierPath(ovalIn: badge).fill()
    let ring = NSBezierPath(ovalIn: badge)
    ring.lineWidth = 22 * scale
    NSColor.white.setStroke()
    ring.stroke()
    let check = NSBezierPath()
    check.move(to: NSPoint(x: 625 * scale, y: 300 * scale))
    check.line(to: NSPoint(x: 672 * scale, y: 252 * scale))
    check.line(to: NSPoint(x: 750 * scale, y: 340 * scale))
    check.lineWidth = 30 * scale
    check.lineCapStyle = .round
    check.lineJoinStyle = .round
    NSColor.white.setStroke()
    check.stroke()
    NSGraphicsContext.restoreGraphicsState()
    return rep.representation(using: .png, properties: [:])!
}

for points in [16, 32, 128, 256, 512] {
    try draw(size: CGFloat(points)).write(to: iconset.appendingPathComponent("icon_\(points)x\(points).png"))
    try draw(size: CGFloat(points * 2)).write(to: iconset.appendingPathComponent("icon_\(points)x\(points)@2x.png"))
}
let task = Process()
task.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
task.arguments = ["-c", "icns", iconset.path, "-o", output]
try task.run()
task.waitUntilExit()
try? FileManager.default.removeItem(at: iconset)
exit(task.terminationStatus)
