// Headless view snapshots: render a SwiftUI view to a PNG without a window, so a view can be
// checked by looking at the picture. Files go to $KPZ_SNAPSHOT_DIR when set (created if
// missing), else to a folder in the temporary directory. Use only demo data in snapshots.

import Foundation
import ImageIO
import SwiftUI
import Testing
import UniformTypeIdentifiers

enum Snapshot {
    /// The folder snapshots are written to.
    static var directory: URL {
        if let path = ProcessInfo.processInfo.environment["KPZ_SNAPSHOT_DIR"], !path.isEmpty {
            return URL(filePath: path, directoryHint: .isDirectory)
        }
        return FileManager.default.temporaryDirectory.appending(
            path: "KPZUISnapshots", directoryHint: .isDirectory)
    }

    /// Renders `view` at `size` (points, at `scale`) in the given colour scheme and writes
    /// `<name>.png`. Returns the file's URL.
    ///
    /// How a view is drawn.
    enum Mode {
        /// SwiftUI's ImageRenderer: pure SwiftUI views only. Views backed by AppKit controls
        /// (List, Table, TextField, Form, NavigationSplitView) come out as a yellow
        /// "unavailable" placeholder.
        case imageRenderer
        /// An NSHostingView in a window that is never shown (not ordered on screen), drawn
        /// with cacheDisplay. Renders AppKit-backed controls too. macOS only.
        case hostingView
    }

    /// Renders `view` at `size` (points; `scale` applies to ImageRenderer, the hosting mode
    /// draws at the window's backing scale, 1x in a test run) in the given colour scheme and
    /// writes `<name>.png`.
    /// Returns the file's URL.
    @MainActor
    @discardableResult
    static func write(
        _ view: some View, name: String, size: CGSize = CGSize(width: 800, height: 500),
        scale: CGFloat = 2, colorScheme: ColorScheme = .light, mode: Mode = .imageRenderer
    ) throws -> URL {
        let content =
            view
            .frame(width: size.width, height: size.height)
            .background(Color(white: colorScheme == .dark ? 0.12 : 1))
            .environment(\.colorScheme, colorScheme)
        let image: CGImage?
        switch mode {
        case .imageRenderer:
            let renderer = ImageRenderer(content: content)
            renderer.scale = scale
            image = renderer.cgImage
        case .hostingView:
            image = hostingImage(content, size: size, colorScheme: colorScheme)
        }
        guard let image else { throw SnapshotError.renderFailed }
        return try writePNG(image, name: name)
    }

    @MainActor
    private static func hostingImage(
        _ content: some View, size: CGSize, colorScheme: ColorScheme
    ) -> CGImage? {
        #if os(macOS)
            let frame = CGRect(origin: .zero, size: size)
            let host = NSHostingView(rootView: content)
            host.frame = frame
            // Never ordered front: the window exists only so AppKit lays the controls out.
            let window = NSWindow(
                contentRect: frame, styleMask: [.borderless], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.appearance = NSAppearance(named: colorScheme == .dark ? .darkAqua : .aqua)
            window.contentView = host
            host.layoutSubtreeIfNeeded()
            host.displayIfNeeded()
            guard let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) else {
                return nil
            }
            host.cacheDisplay(in: host.bounds, to: rep)
            return rep.cgImage
        #else
            return nil
        #endif
    }

    @MainActor
    static func writePNG(_ image: CGImage, name: String) throws -> URL {
        let folder = directory
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let url = folder.appending(path: "\(name).png")
        guard
            let destination = CGImageDestinationCreateWithURL(
                url as CFURL, UTType.png.identifier as CFString, 1, nil)
        else { throw SnapshotError.writeFailed }
        CGImageDestinationAddImage(destination, image, nil)
        guard CGImageDestinationFinalize(destination) else { throw SnapshotError.writeFailed }
        return url
    }
}

enum SnapshotError: Error {
    case renderFailed
    case writeFailed
}
