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
    /// The pasteboard's change count after the write identifies our copy: a timed clear,
    /// and `clearIfOurs()`, only clear while the count is unchanged.
    @MainActor
    public final class SystemClipboard: ClipboardService {
        /// Marker: the content is secret; clipboard managers should not show or store it.
        public static let concealedType = NSPasteboard.PasteboardType(
            "org.nspasteboard.ConcealedType")
        /// Marker: the content is short-lived; clipboard managers should not record it.
        public static let transientType = NSPasteboard.PasteboardType(
            "org.nspasteboard.TransientType")

        private let pasteboard: NSPasteboard
        /// The change count right after our last copy; nil when we hold nothing.
        public private(set) var ownedChangeCount: Int?
        private var clearTask: Task<Void, Never>?

        /// - Parameter pasteboard: `.general` in the app; tests pass
        ///   `NSPasteboard(name:)` with a private name so the user's clipboard is untouched.
        public init(pasteboard: NSPasteboard = .general) {
            self.pasteboard = pasteboard
        }

        public func copy(secret: String, clearAfter: Duration?) {
            clearTask?.cancel()
            clearTask = nil
            pasteboard.prepareForNewContents(with: .currentHostOnly)
            let item = NSPasteboardItem()
            item.setString(secret, forType: .string)
            item.setData(Data(), forType: Self.concealedType)
            item.setData(Data(), forType: Self.transientType)
            guard pasteboard.writeObjects([item]) else {
                ownedChangeCount = nil
                return
            }
            let count = pasteboard.changeCount
            ownedChangeCount = count
            guard let clearAfter else { return }
            clearTask = Task { [weak self] in
                try? await Task.sleep(for: clearAfter)
                guard !Task.isCancelled else { return }
                self?.clear(ifChangeCount: count)
            }
        }

        public func clearIfOurs() {
            guard let count = ownedChangeCount else { return }
            clear(ifChangeCount: count)
        }

        /// True while the pasteboard still holds our last copy.
        public var holdsOurCopy: Bool {
            ownedChangeCount.map { $0 == pasteboard.changeCount } ?? false
        }

        private func clear(ifChangeCount count: Int) {
            clearTask?.cancel()
            clearTask = nil
            defer { ownedChangeCount = nil }
            guard ownedChangeCount == count, pasteboard.changeCount == count else { return }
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
