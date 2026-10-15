// Draws PhoneBridge's app icon (1024 px) and menu bar icon.
//
//   swift scripts/draw-icons.swift <app-icon.png> <tray-icon.png>
//
// The handset is the Material Design "call" icon (Apache License 2.0).

import AppKit

let handset = "M6.62 10.79c1.44 2.83 3.76 5.14 6.59 6.59l2.2-2.2c.27-.27.67-.36 1.02-.24 1.12.37 2.33.57 3.57.57.55 0 1 .45 1 1V20c0 .55-.45 1-1 1-9.39 0-17-7.61-17-17 0-.55.45-1 1-1h3.5c.55 0 1 .45 1 1 0 1.25.2 2.45.57 3.57.11.35.03.74-.25 1.02l-2.2 2.2z"

enum Token { case command(Character), number(CGFloat) }

func tokenize(_ path: String) -> [Token] {
    var tokens: [Token] = []
    var number = ""
    func flush() {
        if let value = Double(number) { tokens.append(.number(CGFloat(value))) }
        number = ""
    }
    for c in path {
        if c.isLetter && c != "e" {
            flush(); tokens.append(.command(c))
        } else if c == "-" && !number.isEmpty && number.last != "e" {
            flush(); number = "-"
        } else if c == "." && number.contains(".") {
            flush(); number = "."
        } else if c == " " || c == "," {
            flush()
        } else {
            number.append(c)
        }
    }
    flush()
    return tokens
}

/// Supports the commands the Material icon uses: M m L l H h V v C c Z z.
func parse(_ path: String) -> CGPath {
    let result = CGMutablePath()
    var tokens = tokenize(path)[...]
    var command: Character = "M"
    var point = CGPoint.zero
    var start = CGPoint.zero
    func next() -> CGFloat {
        if case .number(let n)? = tokens.first { tokens = tokens.dropFirst(); return n }
        fatalError("expected a number")
    }
    while let token = tokens.first {
        if case .command(let c) = token { command = c; tokens = tokens.dropFirst() }
        let relative = command.isLowercase
        let base = relative ? point : .zero
        switch command.uppercased() {
        case "M":
            point = CGPoint(x: base.x + next(), y: base.y + next())
            start = point
            result.move(to: point)
            command = relative ? "l" : "L"
        case "L":
            point = CGPoint(x: base.x + next(), y: base.y + next())
            result.addLine(to: point)
        case "H":
            point = CGPoint(x: (relative ? point.x : 0) + next(), y: point.y)
            result.addLine(to: point)
        case "V":
            point = CGPoint(x: point.x, y: (relative ? point.y : 0) + next())
            result.addLine(to: point)
        case "C":
            let c1 = CGPoint(x: base.x + next(), y: base.y + next())
            let c2 = CGPoint(x: base.x + next(), y: base.y + next())
            point = CGPoint(x: base.x + next(), y: base.y + next())
            result.addCurve(to: point, control1: c1, control2: c2)
        case "Z":
            result.closeSubpath()
            point = start
        default:
            fatalError("unsupported path command \(command)")
        }
    }
    return result
}

func bitmap(_ size: Int, draw: (CGContext) -> Void) -> NSBitmapImageRep {
    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: size, pixelsHigh: size, bitsPerSample: 8,
        samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
        bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    draw(NSGraphicsContext.current!.cgContext)
    NSGraphicsContext.restoreGraphicsState()
    return rep
}

/// Draws the 24-unit handset path into `rect`, flipped from SVG's top-left origin.
func drawHandset(_ context: CGContext, in rect: CGRect) {
    let scale = rect.width / 24
    var transform = CGAffineTransform(translationX: rect.minX, y: rect.maxY).scaledBy(x: scale, y: -scale)
    if let shape = parse(handset).copy(using: &transform) {
        context.addPath(shape)
        context.fillPath()
    }
}

/// Two arcs above the handset for "connected over the air".
func drawWaves(_ context: CGContext, center: CGPoint, radii: [CGFloat], width: CGFloat) {
    context.setLineWidth(width)
    context.setLineCap(.round)
    for radius in radii {
        context.addArc(center: center, radius: radius, startAngle: .pi * 0.08, endAngle: .pi * 0.42, clockwise: false)
        context.strokePath()
    }
}

func save(_ rep: NSBitmapImageRep, to path: String) {
    let data = rep.representation(using: .png, properties: [:])!
    try! data.write(to: URL(fileURLWithPath: path))
}

let arguments = CommandLine.arguments
guard arguments.count == 3 else {
    FileHandle.standardError.write("usage: draw-icons.swift <app-icon.png> <tray-icon.png>\n".data(using: .utf8)!)
    exit(2)
}

let appIcon = bitmap(1024) { context in
    // Body inset and corner radius follow Apple's macOS icon grid.
    let body = CGRect(x: 100, y: 100, width: 824, height: 824)
    let rounded = CGPath(roundedRect: body, cornerWidth: 186, cornerHeight: 186, transform: nil)

    context.saveGState()
    context.setShadow(offset: CGSize(width: 0, height: -10), blur: 28, color: NSColor(white: 0, alpha: 0.35).cgColor)
    context.addPath(rounded)
    context.setFillColor(NSColor.black.cgColor)
    context.fillPath()
    context.restoreGState()

    context.saveGState()
    context.addPath(rounded)
    context.clip()
    let colors = [
        NSColor(srgbRed: 0.20, green: 0.83, blue: 0.53, alpha: 1).cgColor,
        NSColor(srgbRed: 0.05, green: 0.55, blue: 0.91, alpha: 1).cgColor,
    ] as CFArray
    let gradient = CGGradient(colorsSpace: CGColorSpace(name: CGColorSpace.sRGB), colors: colors, locations: [0, 1])!
    context.drawLinearGradient(gradient, start: CGPoint(x: 100, y: 924), end: CGPoint(x: 924, y: 100), options: [])
    context.restoreGState()

    context.setFillColor(NSColor.white.cgColor)
    context.setStrokeColor(NSColor.white.cgColor)
    drawHandset(context, in: CGRect(x: 250, y: 215, width: 500, height: 500))
    drawWaves(context, center: CGPoint(x: 560, y: 560), radii: [150, 240], width: 44)
}

let trayIcon = bitmap(64) { context in
    context.setFillColor(NSColor.black.cgColor)
    context.setStrokeColor(NSColor.black.cgColor)
    drawHandset(context, in: CGRect(x: 4, y: 2, width: 50, height: 50))
    drawWaves(context, center: CGPoint(x: 33, y: 31), radii: [15, 24], width: 5)
}

save(appIcon, to: arguments[1])
save(trayIcon, to: arguments[2])
