// From the repository root: swift tools/render-icons.swift, then python tools/windows/make-icon.py.
// The same vector drawing supplies the launcher, in-app artwork and standalone mascot.
// Coordinates use a 1024-unit square. Reflect the cheeks and ears about the centre.
import AppKit

let navy = "171F2D", teal = "00B9A5", ivory = "FCFAF4", sand = "E1D8CA", slate = "50667B"
func setFill(_ color: String, on context: CGContext) {
    let rgb = Int(color, radix: 16)!
    context.setFillColor(red: CGFloat(rgb >> 16) / 255, green: CGFloat((rgb >> 8) & 255) / 255,
                         blue: CGFloat(rgb & 255) / 255, alpha: 1)
}

struct Shape {
    let fill: String
    let d: String

    init(_ color: String, _ path: String) {
        fill = color
        d = path
    }

    // Only the absolute path commands used here. Android and SVG consume the same strings.
    func draw(_ context: CGContext) {
        var tokens = d.split(separator: " ").makeIterator()
        func point() -> CGPoint {
            CGPoint(x: Double(tokens.next()!)!, y: Double(tokens.next()!)!)
        }
        let path = CGMutablePath()
        while let command = tokens.next() {
            switch command {
            case "M": path.move(to: point())
            case "L": path.addLine(to: point())
            case "Q":
                let control = point()
                path.addQuadCurve(to: point(), control: control)
            case "C":
                let a = point(), b = point()
                path.addCurve(to: point(), control1: a, control2: b)
            case "Z": path.closeSubpath()
            default: fatalError("Unknown drawing command \(command)")
            }
        }
        setFill(fill, on: context)
        context.addPath(path)
        context.fillPath()
    }
}

let silhouette = Shape(navy, """
M 356 225 Q 512 164 668 225 C 815 75 905 278 806 384 L 897 587 L 857 581 Q 876 620 883 643 Q 835 648 793 665 L 818 690 Q 701 716 645 771 Q 629 796 604 807 C 555 867 469 867 420 807 Q 395 796 379 771 Q 323 716 206 690 L 231 665 Q 189 648 141 643 Q 148 620 167 581 L 127 587 L 218 384 C 119 278 209 75 356 225 Z
""")
let ear = Shape(ivory, "M 201 282 C 201 189 265 159 351 253 L 314 288 C 281 211 221 209 201 282 Z")
let cheek = Shape(ivory, "M 164 558 L 211 454 Q 236 432 260 421 Q 305 469 310 498 Q 311 556 361 591 Q 387 624 378 697 Q 389 730 418 766 L 403 755 Q 344 651 172 625 Q 190 580 210 553 Q 181 555 164 558 Z")
let blaze = Shape(ivory, "M 430 226 Q 512 209 594 226 Q 612 289 622 365 Q 597 436 590 495 L 571 608 C 573 627 627 651 637 711 Q 620 798 520 773 L 504 773 Q 404 798 387 711 C 397 651 451 627 453 608 L 434 495 Q 427 436 402 365 Q 412 289 430 226 Z")
let lock = Shape(navy, "M 493 403 C 452 383 467 322 512 322 C 557 322 572 383 531 403 L 545 493 L 479 493 Z")
let nose = Shape(navy, "M 512 665 C 617 665 596 761 520 773 L 523 792 L 501 792 L 504 773 C 428 761 407 665 512 665 Z")
let eye = Shape(ivory, "M 376 508 C 376 496 394 496 394 508 C 394 520 376 520 376 508 Z")
let chin = Shape(sand, "M 451 808 C 480 809 496 801 512 801 C 528 801 544 809 573 808 Q 512 850 451 808 Z")
let details = [
    ear, Shape(sand, "M 201 282 C 206 225 260 173 331 273 L 314 288 C 281 211 221 209 201 282 Z"),
    Shape(slate, "M 373 243 Q 402 232 431 226 Q 414 288 402 365 L 396 432 Q 424 461 435 497 L 402 365 Z"),
    Shape(slate, "M 275 337 Q 236 387 211 454 L 291 461 Q 254 386 275 337 Z"),
    Shape(slate, "M 250 677 L 282 650 L 325 688 Q 283 675 250 677 Z"),
    cheek,
    Shape(sand, "M 164 558 Q 201 533 259 525 Q 233 558 218 597 Q 341 622 396 724 Q 424 781 484 750 L 512 781 Q 429 817 394 748 Q 344 651 172 625 Q 190 580 210 553 Q 181 555 164 558 Z"),
    Shape(slate, "M 432 634 L 444 550 L 453 608 L 446 669 Z"),
    Shape("A3AFBA", "M 432 634 L 453 608 L 446 669 Z"),
    Shape(slate, "M 346 484 C 378 453 410 481 415 516 Q 399 474 346 484 Z M 350 504 L 363 498 C 344 530 381 554 405 535 L 413 549 Q 404 544 394 548 C 366 556 343 532 350 504 Z"),
    eye,
]
let highlight = Shape(slate, "M 468 694 C 468 676 556 676 556 694 C 556 710 468 710 468 694 Z")

// At menu-bar sizes drop the shadows and enlarge the highlights, keyhole and white stripes.
let compact = [
    ear,
    Shape(ivory, "M 170 557 L 244 403 Q 289 439 306 521 Q 327 575 372 596 L 411 745 Q 306 638 180 620 L 215 545 Z"),
    Shape(ivory, "M 349 508 C 349 457 420 457 420 508 C 420 559 349 559 349 508 Z"),
]
let boldLock = Shape(navy, "M 485 405 C 431 373 456 294 512 294 C 568 294 593 373 539 405 L 558 505 L 466 505 Z")

func write(_ file: String, _ data: Data) throws {
    let url = URL(fileURLWithPath: file)
    try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
    try data.write(to: url)
}

enum Surface { case square, mac, tile, wide, mascot }
func png(_ file: String, _ pixels: Int, _ surface: Surface) throws {
    let width = surface == .wide ? 310 : pixels
    let opaque = surface == .square
    let cg = CGContext(data: nil, width: width, height: pixels, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: (opaque ? CGImageAlphaInfo.noneSkipLast : .premultipliedLast).rawValue)!
    cg.translateBy(x: CGFloat(width) / 2, y: CGFloat(pixels) / 2)
    let size = CGFloat(pixels) * (surface == .mac ? 824 : 1024) / 1024
    cg.scaleBy(x: size / 1024, y: -size / 1024)
    if surface != .mascot {
        let r: CGFloat = opaque ? 0 : 232
        cg.addPath(CGPath(roundedRect: CGRect(x: -512, y: -512, width: 1024, height: 1024),
                          cornerWidth: r, cornerHeight: r, transform: nil))
        setFill(teal, on: cg)
        cg.fillPath()
    }
    let small = pixels <= 48
    let zoom: CGFloat = small ? 1.17 : 1
    cg.scaleBy(x: zoom, y: zoom)
    cg.translateBy(x: -512, y: -512)
    silhouette.draw(cg)
    blaze.draw(cg)
    for mirror in [false, true] {
        cg.saveGState()
        if mirror { cg.translateBy(x: 1024, y: 0); cg.scaleBy(x: -1, y: 1) }
        for part in small ? compact : details { part.draw(cg) }
        cg.restoreGState()
    }
    (small ? boldLock : lock).draw(cg)
    nose.draw(cg)
    if !small { highlight.draw(cg); chin.draw(cg) }

    let encoded = NSBitmapImageRep(cgImage: cg.makeImage()!).representation(using: .png, properties: [:])!
    // Only pixel and colour data. The system encoder can add EXIF.
    var data = Data(encoded.prefix(8))
    var i = 8
    while i < encoded.count {
        let length = encoded[i..<(i + 4)].reduce(0) { $0 * 256 + Int($1) }
        let chunk = String(decoding: encoded[(i + 4)..<(i + 8)], as: UTF8.self)
        let end = i + 12 + length
        if ["IHDR", "PLTE", "IDAT", "IEND", "tRNS", "sRGB", "iCCP", "cHRM", "gAMA"].contains(chunk) {
            data.append(encoded[i..<end])
        }
        i = end
    }
    try write(file, data)
}

for points in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        try png("apple/App-macOS/Assets.xcassets/AppIcon.appiconset/Vault-\(points)x\(points)-\(scale)x.png",
                points * scale, .mac)
    }
}
try png("apple/App-iOS/Assets.xcassets/AppIcon.appiconset/Vault.png", 1024, .square)
try png("apple/Packages/KPZUI/Sources/KPZUI/Resources/AppLogo.png", 384, .square)
try png("packaging/mascot.png", 1024, .mascot)

func svgPaths(_ shapes: [Shape]) -> String {
    shapes.map { "<path fill=\"#\($0.fill)\" d=\"\($0.d)\"/>" }.joined(separator: "\n")
}
let mascot = """
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="1024" height="1024">
<title>VaultBadger mascot</title>
\(svgPaths([silhouette, blaze]))
<g id="badger-left">
\(svgPaths(details))
</g>
<use href="#badger-left" transform="translate(1024 0) scale(-1 1)"/>
\(svgPaths([lock, nose, highlight, chin]))
</svg>

"""
try write("packaging/mascot.svg", Data(mascot.utf8))

try png("packaging/google-play/icon.png", 512, .square)
try png("site/img/favicon.png", 32, .tile)
for n in [128, 512] { try png("site/img/icon-\(n).png", n, .tile) }
for n in [64, 256] { try png("packaging/dropbox/icon-\(n).png", n, .tile) }
for (name, n) in [("Square44x44Logo", 44), ("Square150x150Logo", 150), ("StoreLogo", 50), ("Wide310x150Logo", 150)] {
    try png("packaging/windows/Assets/\(name).png", n, name.hasPrefix("Wide") ? .wide : .tile)
}

// Adaptive icons use a 108 dp canvas. Keep the face in the centre 66 dp safe circle.
// In-app artwork has its own tile. The monochrome layer draws only the light markings.
func vector(_ name: String, _ parts: String, size: Int = 108, viewport: Int = 1320) throws {
    let text = """
    <!-- Generated by tools/render-icons.swift -->
    <vector xmlns:android="http://schemas.android.com/apk/res/android"
        android:width="\(size)dp" android:height="\(size)dp"
        android:viewportWidth="\(viewport)" android:viewportHeight="\(viewport)">
    \(parts)
    </vector>

    """
    try write("android/app/src/main/res/drawable/\(name).xml", Data(text.utf8))
}
func xml(_ shapes: [Shape]) -> String {
    shapes.map { "        <path android:fillColor=\"#\($0.fill)\" android:pathData=\"\($0.d)\" />" }.joined(separator: "\n")
}
let face = """
\(xml([silhouette, blaze] + details))
        <group android:pivotX="512" android:scaleX="-1">
    \(xml(details).replacingOccurrences(of: "\n", with: "\n    "))
        </group>
\(xml([lock, nose, highlight, chin]))
"""
try vector("ic_launcher_background", xml([Shape(teal, "M 0 0 L 1320 0 L 1320 1320 L 0 1320 Z")]))
try vector("ic_launcher_foreground", """
    <group android:translateX="148" android:translateY="148">
\(face)
    </group>
""")
try vector("ic_badger", """
    <group>
\(xml([Shape(teal, "M 232 0 L 792 0 Q 1024 0 1024 232 L 1024 792 Q 1024 1024 792 1024 L 232 1024 Q 0 1024 0 792 L 0 232 Q 0 0 232 0 Z")]))
\(face)
    </group>
""", size: 72, viewport: 1024)
let markings = compact.map { $0.d }.joined(separator: " ")
try vector("ic_launcher_monochrome", """
    <group android:translateX="148" android:translateY="148">
        <path android:fillColor="#FFFFFF" android:fillType="evenOdd"
            android:pathData="\(blaze.d) \(boldLock.d) \(nose.d)" />
        <path android:fillColor="#FFFFFF" android:pathData="\(markings)" />
        <group android:pivotX="512" android:scaleX="-1">
            <path android:fillColor="#FFFFFF" android:pathData="\(markings)" />
        </group>
    </group>
""")
