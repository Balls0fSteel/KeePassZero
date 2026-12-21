// Run from the repository root with "swift tools/render-mac-icon.swift".
// The zero is a vault dial with a keyhole at its center.
import AppKit

let phone = CommandLine.arguments.contains("--iphone")
let catalog = URL(fileURLWithPath: phone ? "apple/App-iOS/Assets.xcassets" : "apple/App-macOS/Assets.xcassets")
let icons = catalog.appendingPathComponent("AppIcon.appiconset")
try FileManager.default.createDirectory(at: icons, withIntermediateDirectories: true)
let info: [String: Any] = ["version": 1, "author": "xcode"]
func manifest(_ folder: URL, _ object: [String: Any]) throws {
    try JSONSerialization.data(withJSONObject: object, options: [.prettyPrinted, .sortedKeys])
        .write(to: folder.appendingPathComponent("Contents.json"))
}
try manifest(catalog, ["info": info])
func color(_ hex: Int) -> NSColor {
    NSColor(srgbRed: CGFloat(hex >> 16) / 255, green: CGFloat((hex >> 8) & 255) / 255,
            blue: CGFloat(hex & 255) / 255, alpha: 1)
}

func render(_ pixels: Int) throws -> Data {
    let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    defer { NSGraphicsContext.restoreGraphicsState() }
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
    let scale = CGFloat(pixels) / 1024
    NSGraphicsContext.current!.cgContext.scaleBy(x: scale, y: scale)
    func face(_ width: CGFloat, _ height: CGFloat, _ radius: CGFloat, _ top: Int, _ bottom: Int) {
        let bounds = NSRect(x: 512 - width / 2, y: 512 - height / 2, width: width, height: height)
        let path = NSBezierPath(roundedRect: bounds, xRadius: radius, yRadius: radius)
        NSGradient(starting: color(top), ending: color(bottom))!.draw(in: path, angle: -90)
    }
    if phone {
        face(1024, 1024, 0, 0x14798a, 0x081630)
    } else {
        face(824, 824, 188, 0x37dfcc, 0x072449)
        face(814, 814, 183, 0x14798a, 0x081630)
    }
    if pixels >= 64 {
        for tick in 0..<32 {
            NSGraphicsContext.saveGraphicsState()
            let transform = NSAffineTransform()
            transform.translateX(by: 512, yBy: 512)
            transform.rotate(byDegrees: CGFloat(tick) * 11.25)
            transform.concat()
            color(tick % 4 == 0 ? 0x89fbe6 : 0x45949d).setFill()
            NSRect(x: -5, y: 324, width: 10, height: tick % 4 == 0 ? 32 : 14).fill()
            NSGraphicsContext.restoreGraphicsState()
        }
    }
    face(486, 590, 243, 0xffffff, 0x7af6dc)
    face(312, 416, 156, 0x062039, 0x103953)
    color(0x83ffde).setFill()
    NSBezierPath(ovalIn: NSRect(x: 436, y: 484, width: 152, height: 152)).fill()
    let stem = NSBezierPath()
    stem.move(to: NSPoint(x: 483, y: 527))
    stem.line(to: NSPoint(x: 541, y: 527))
    stem.line(to: NSPoint(x: 565, y: 404))
    stem.line(to: NSPoint(x: 459, y: 404))
    stem.close()
    stem.fill()
    // Retain the pixel and color chunks only. The encoder can add EXIF.
    var output = bitmap
    if phone {
        let rgb = CGContext(data: nil, width: pixels, height: pixels, bitsPerComponent: 8,
            bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
        rgb.draw(bitmap.cgImage!, in: CGRect(x: 0, y: 0, width: pixels, height: pixels))
        output = NSBitmapImageRep(cgImage: rgb.makeImage()!)
    }
    let encoded = output.representation(using: .png, properties: [:])!
    var png = Data(encoded.prefix(8))
    var index = 8
    while index < encoded.count {
        let length = encoded[index..<(index + 4)].reduce(0) { $0 * 256 + Int($1) }
        let name = String(decoding: encoded[(index + 4)..<(index + 8)], as: UTF8.self)
        let end = index + 12 + length
        if ["IHDR", "PLTE", "IDAT", "IEND", "tRNS", "sRGB", "iCCP", "cHRM", "gAMA"].contains(name) {
            png.append(encoded[index..<end])
        }
        index = end
    }
    return png
}

if phone {
    try render(1024).write(to: icons.appendingPathComponent("Vault.png"))
    try manifest(icons, ["info": info, "images": [
        ["size": "1024x1024", "idiom": "universal", "platform": "ios", "filename": "Vault.png"]
    ]])
    exit(0)
}

var images: [[String: String]] = []
for points in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        let size = "\(points)x\(points)"
        let file = "Vault-\(size)-\(scale)x.png"
        try render(points * scale).write(to: icons.appendingPathComponent(file))
        images.append(["size": size, "idiom": "mac", "scale": "\(scale)x", "filename": file])
    }
}
try manifest(icons, ["info": info, "images": images])
