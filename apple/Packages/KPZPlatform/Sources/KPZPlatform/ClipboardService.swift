// Copying secrets (D12): mark them concealed and transient so clipboard managers and
// Universal Clipboard skip them, clear them after a delay, and only if the clipboard still
// holds what we put there.

import Foundation

/// Puts secrets on the clipboard and takes them off again.
@MainActor
public protocol ClipboardService: AnyObject {
    /// Copies `secret`, marked concealed and local-only. When `clearAfter` is not nil, the
    /// clipboard is cleared after that time if it still holds this copy.
    func copy(secret: String, clearAfter: Duration?)

    /// Clears the clipboard if it still holds the last thing we copied.
    func clearIfOurs()
}

extension ClipboardService {
    /// Copies UTF-8 bytes (as the core returns secrets) as text.
    public func copy(secret: Data, clearAfter: Duration?) {
        copy(secret: String(decoding: secret, as: UTF8.self), clearAfter: clearAfter)
    }
}

#if os(macOS)
    import AppKit

    /// The system pasteboard (or a named one in tests).
    ///
    /// A copy writes one item with the text and the nspasteboard.org markers
    /// `org.nspasteboard.ConcealedType` and `org.nspasteboard.TransientType`, so clipboard
    /// managers neither show nor keep it, and is made with
    /// `NSPasteboard.ContentsOptions.currentHostOnly`, so it stays off Universal Clipboard.
    /// Our copy is identified by two things: the pasteboard's change count right after the
    /// write, and a private marker type (`copyMarkerType`) holding a random value made for
    /// that copy. A timed clear, and `clearIfOurs()`, only clear while both still match, so
    /// content another process wrote in between is never taken for ours.
    @MainActor
    public final class SystemClipboard: ClipboardService {
        /// Marker: the content is secret; clipboard managers should not show or store it.
        public static let concealedType = NSPasteboard.PasteboardType(
            "org.nspasteboard.ConcealedType")
        /// Marker: the content is short-lived; clipboard managers should not record it.
        public static let transientType = NSPasteboard.PasteboardType(
            "org.nspasteboard.TransientType")
        /// Private marker: a random value per copy, to recognise our own copy.
        public static let copyMarkerType = NSPasteboard.PasteboardType(
            "app.keepasszero.copy-marker")

        /// What identifies one copy of ours.
        struct Ownership: Equatable {
            var changeCount: Int
            var marker: Data
        }

        private let pasteboard: NSPasteboard
        /// Our last copy; nil when we hold nothing.
        private var owned: Ownership?
        private var clearTask: Task<Void, Never>?

        /// - Parameter pasteboard: `.general` in the app; tests pass
        ///   `NSPasteboard(name:)` with a private name so the user's clipboard is untouched.
        public init(pasteboard: NSPasteboard = .general) {
            self.pasteboard = pasteboard
        }

        /// The change count right after our last copy; nil when we hold nothing.
        public var ownedChangeCount: Int? { owned?.changeCount }

        public func copy(secret: String, clearAfter: Duration?) {
            clearTask?.cancel()
            clearTask = nil
            owned = nil
            let marker = Data(UUID().uuidString.utf8)
            pasteboard.prepareForNewContents(with: .currentHostOnly)
            let item = NSPasteboardItem()
            item.setString(secret, forType: .string)
            item.setData(Data(), forType: Self.concealedType)
            item.setData(Data(), forType: Self.transientType)
            item.setData(marker, forType: Self.copyMarkerType)
            guard pasteboard.writeObjects([item]) else { return }
            let ownership = Ownership(changeCount: pasteboard.changeCount, marker: marker)
            // Another process may have written between the write and the count: then the
            // marker is not ours and we own nothing.
            guard Self.holds(ownership, in: pasteboard) else { return }
            owned = ownership
            guard let clearAfter else { return }
            clearTask = Task { [weak self] in
                try? await Task.sleep(for: clearAfter)
                guard !Task.isCancelled else { return }
                self?.clear(if: ownership)
            }
        }

        public func clearIfOurs() {
            guard let owned else { return }
            clear(if: owned)
        }

        /// True while the pasteboard still holds our last copy.
        public var holdsOurCopy: Bool {
            owned.map { Self.holds($0, in: pasteboard) } ?? false
        }

        /// True when `pasteboard` holds the copy `ownership` describes: same change count and
        /// the same marker value.
        static func holds(_ ownership: Ownership, in pasteboard: NSPasteboard) -> Bool {
            pasteboard.changeCount == ownership.changeCount
                && pasteboard.data(forType: copyMarkerType) == ownership.marker
        }

        private func clear(if ownership: Ownership) {
            clearTask?.cancel()
            clearTask = nil
            defer { owned = nil }
            guard owned == ownership, Self.holds(ownership, in: pasteboard) else { return }
            pasteboard.clearContents()
        }
    }
#endif

/// A clipboard in memory for tests and previews.
@MainActor
public final class InMemoryClipboard: ClipboardService {
    /// What is on this clipboard now.
    public private(set) var contents: String?
    /// The `clearAfter` of the last copy.
    public private(set) var lastClearAfter: Duration?

    public init() {}

    public func copy(secret: String, clearAfter: Duration?) {
        contents = secret
        lastClearAfter = clearAfter
    }

    public func clearIfOurs() {
        contents = nil
    }
}
