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
            kCGImageSourceThumbnailMaxPixelSize: 128,
        ] as CFDictionary)
    }
}

/// An entry's tile at `size` points (D42): its own picture, its standard icon, or the letter of
/// its title. Only a decoration: the title says what the entry is.
public struct EntryIcon: View {
    let iconID: Int
    let customIconID: String?
    let title: String
    let images: CustomIconImages?
    let size: CGFloat
    /// The tile grows with the text beside it (always 1 on the Mac).
    @ScaledMetric(relativeTo: .body) private var textScale: CGFloat = 1
    @State private var image: CGImage?
    @Environment(\.colorScheme) private var scheme

    init(iconID: Int, customIconID: String?, title: String, images: CustomIconImages?, size: CGFloat) {
        self.iconID = iconID
        self.customIconID = customIconID
        self.title = title
        self.images = images
        self.size = size
    }

    /// The icon of a row in `library`'s list.
    public init(row: EntryRow, library: LibraryModel, size: CGFloat = 20) {
        self.init(
            iconID: row.iconID, customIconID: row.customIconID, title: row.title,
            images: library.iconImages, size: size)
    }

    public var body: some View {
        Group {
            if let customIconID, let images {
                Group {
                    if let image = images.loaded(customIconID) ?? image {
                        Image(decorative: image, scale: 2).resizable().scaledToFill()
                    } else {
                        tile
                    }
                }
                .task(id: customIconID) {
                    image = nil
                    image = await images.image(customIconID)
                }
            } else {
                tile
            }
        }
        .frame(width: side, height: side)
        .clipShape(.rect(cornerRadius: side * 0.22, style: .continuous))
        .accessibilityHidden(true)
    }

    private var side: CGFloat { size * min(max(textScale, 1), 1.5) }

    private var tile: some View {
        let badge = entryBadge(title: title, dark: scheme == .dark)
        return ZStack {
            Color(rgb: badge.background)
            if iconID == 0, !badge.letter.isEmpty {
                Text(verbatim: badge.letter)
                    .font(.system(size: side * 0.54, weight: .semibold, design: .rounded))
                    .fixedSize()
            } else {
                Image(systemName: StandardIcon.symbol(iconID)).resizable().scaledToFit()
                    .fontWeight(.medium)
                    .padding(side * 0.22)
            }
        }
        .foregroundStyle(Color(rgb: badge.text))
    }
}

extension Color {
    /// 0xRRGGBB, as the core gives colours.
    fileprivate init(rgb: UInt32) {
        self.init(
            .sRGB, red: Double(rgb >> 16 & 0xFF) / 255, green: Double(rgb >> 8 & 0xFF) / 255,
            blue: Double(rgb & 0xFF) / 255)
    }
}

/// The quiet marks at the end of a row: favorite, one-time code, passkey.
public struct EntryMarks: View {
    let row: EntryRow

    public init(row: EntryRow) { self.row = row }

    public var body: some View {
        if row.isFavorite || row.hasOneTimeCode || row.hasPasskey {
            HStack(spacing: 5) {
                if row.hasPasskey {
                    Image(systemName: "person.badge.key.fill").accessibilityLabel(Text(L("Has a passkey")))
                }
                if row.hasOneTimeCode {
                    Image(systemName: "timer").accessibilityLabel(Text(L("Has a one-time code")))
                }
                if row.isFavorite {
                    Image(systemName: "star.fill").accessibilityLabel(Text(L("Favorite")))
                }
            }
            .font(.caption)
            .foregroundStyle(.secondary)
            .fixedSize()
        }
    }
}

/// A row of a list (D42): tile, title over user name (else the address), marks.
public struct EntryRowLabel: View {
    let row: EntryRow
    let library: LibraryModel
    let tileSize: CGFloat

    public init(row: EntryRow, library: LibraryModel, tileSize: CGFloat) {
        self.row = row
        self.library = library
        self.tileSize = tileSize
    }

    public var body: some View {
        HStack(spacing: tileSize * 0.34) {
            EntryIcon(row: row, library: library, size: tileSize)
            EntryRowText(title: row.title, userName: row.userName, url: row.url)
            Spacer(minLength: 4)
            EntryMarks(row: row)
        }
    }
}

/// The two lines of a row. One line each: a line break in a title must not make a row higher.
struct EntryRowText: View {
    let title: String
    let userName: String
    let url: String
    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        let detail = userName.isEmpty ? shortAddress(url) : userName
        ZStack(alignment: .leading) {
            // Keeps every row at one height; a title alone stands in the middle of it.
            lines(title: Text(verbatim: " "), detail: " ").hidden()
            lines(
                title: title.isEmpty ? Text(L("Untitled")) : Text(verbatim: title), detail: detail)
        }
        .lineLimit(textSize.isAccessibilitySize ? 2 : 1)
    }

    private func lines(title: Text, detail: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            title
            #if os(macOS)
                .font(.body.weight(.medium))
            #else
                .font(.body.weight(.semibold))
            #endif
            if !detail.isEmpty {
                Text(verbatim: detail)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
        }
    }
}

/// An address as a list shows it: without the scheme, "www." and a last slash.
func shortAddress(_ url: String) -> String {
    var text = Substring(url)
    for scheme in ["https://", "http://"] where text.lowercased().hasPrefix(scheme) {
        text = text.dropFirst(scheme.count)
        break
    }
    if text.lowercased().hasPrefix("www.") { text = text.dropFirst(4) }
    if text.hasSuffix("/") { text = text.dropLast() }
    return String(text)
}
