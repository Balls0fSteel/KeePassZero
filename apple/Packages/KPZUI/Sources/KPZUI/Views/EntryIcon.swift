// The icon of an entry: one of the standard KeePass icons, or an image kept in the database.

import ImageIO
import KPZCore
import SwiftUI
import UniformTypeIdentifiers

/// The database's own icons as small images. Each one is read and decoded once, off the main
/// thread, however many entries show it.
@MainActor
final class CustomIconImages {
    private var vault: Vault?
    private var images: [String: CGImage] = [:]
    /// Images being read, so rows that appear together ask once.
    private var loading: [String: Task<CGImage?, Never>] = [:]

    init(vault: Vault?) { self.vault = vault }

    func loaded(_ id: String) -> CGImage? { images[id] }

    func image(_ id: String) async -> CGImage? {
        if let image = images[id] { return image }
        if let task = loading[id] { return await task.value }
        guard let vault else { return nil }
        let task = Task { () -> CGImage? in
            try? await offMain { try Self.thumbnail(vault.customIcon(id: id)) }
        }
        loading[id] = task
        let image = await task.value
        // Not after a lock.
        if self.vault != nil { images[id] = image }
        return image
    }

    /// Lock: nothing is read any more.
    func discard() {
        vault = nil
        images = [:]
        loading = [:]
    }

    /// Decodes only a small thumbnail, and only of a PNG.
    nonisolated static func thumbnail(_ data: Data) -> CGImage? {
        guard data.count <= 256 * 1024,
            let source = CGImageSourceCreateWithData(data as CFData, nil),
            CGImageSourceGetType(source) as String? == UTType.png.identifier
        else { return nil }
        return CGImageSourceCreateThumbnailAtIndex(source, 0, [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceThumbnailMaxPixelSize: 64,
        ] as CFDictionary)
    }
}

/// An entry's icon at `size` points. Only a decoration: the title says what the entry is.
public struct EntryIcon: View {
    let iconID: Int
    let customIconID: String?
    let images: CustomIconImages?
    let size: CGFloat
    @State private var image: CGImage?

    init(iconID: Int, customIconID: String?, images: CustomIconImages?, size: CGFloat) {
        self.iconID = iconID
        self.customIconID = customIconID
        self.images = images
        self.size = size
    }

    /// The icon of a row in `library`'s list.
    public init(row: EntryRow, library: LibraryModel, size: CGFloat = 16) {
        self.init(
            iconID: row.iconID, customIconID: row.customIconID, images: library.iconImages,
            size: size)
    }

    public var body: some View {
        Group {
            if let customIconID, let images {
                Group {
                    if let image = images.loaded(customIconID) ?? image {
                        Image(decorative: image, scale: 2).resizable().scaledToFit()
                    } else {
                        symbol
                    }
                }
                .task(id: customIconID) {
                    image = nil
                    image = await images.image(customIconID)
                }
            } else {
                symbol
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }

    private var symbol: some View {
        Image(systemName: StandardIcon.symbol(iconID)).resizable().scaledToFit()
            .fontWeight(.regular)
    }
}
