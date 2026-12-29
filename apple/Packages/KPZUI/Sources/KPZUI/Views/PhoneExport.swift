// Files on their way out of the iPhone app through the Files picker: the CSV export, an
// attachment, a new key file, a new database.

import Foundation
import SwiftUI

/// The place of such a file. It may not be encrypted: it lies in a protected folder of its
/// own only while the picker is open.
///
/// SwiftUI's `fileExporter` is not used on the iPhone: it writes the file to the temporary
/// folder before the picker shows and leaves it there when the picker is cancelled.
public enum PhoneExport {
    private static var temporary: URL { FileManager.default.temporaryDirectory }
    private static var folder: URL { temporary.appending(path: "Export", directoryHint: .isDirectory) }
    /// First asked at launch, before any export: what is older was left behind.
    private static let started = Date()
    private static let ofDatabase = "db-"

    /// A place for a file called `name`, in a fresh folder. `fromDatabase`: a lock removes it.
    public static func place(named name: String, fromDatabase: Bool = false) throws -> URL {
        _ = started
        let own = folder.appending(
            path: (fromDatabase ? ofDatabase : "new-") + UUID().uuidString, directoryHint: .isDirectory)
        try FileManager.default.createDirectory(
            at: own, withIntermediateDirectories: true,
            attributes: [.protectionKey: FileProtectionType.complete])
        return own.appending(path: fileName(name), directoryHint: .notDirectory)
    }

    /// Writes `data` to a place of its own.
    public static func write(_ data: Data, named name: String, fromDatabase: Bool) throws -> URL {
        let url = try place(named: name, fromDatabase: fromDatabase)
        do {
            try data.write(to: url, options: [.completeFileProtection, .withoutOverwriting])
        } catch {
            clear(url)
            throw error
        }
        return url
    }

    /// `name` without what a file name cannot hold. The ending stays when a long name is cut.
    public static func fileName(_ name: String) -> String {
        let parts = name.components(separatedBy: CharacterSet(charactersIn: "/:\\").union(.controlCharacters))
        let trimmed = parts.joined(separator: "-")
            .trimmingCharacters(in: CharacterSet(charactersIn: ".").union(.whitespaces))
        guard !trimmed.isEmpty else { return "File" }
        let longest = 200  // bytes; a file system takes 255
        guard trimmed.utf8.count > longest else { return trimmed }
        let dot = trimmed.lastIndex(of: ".")
        let ending = dot.map { String(trimmed[$0...]) } ?? ""
        let keeps = !ending.isEmpty && ending.utf8.count <= 20
        var stem = keeps ? String(trimmed[..<dot!]) : trimmed
        while stem.utf8.count > longest - (keeps ? ending.utf8.count : 0) { stem.removeLast() }
        return stem + (keeps ? ending : "")
    }

    /// Removes the file placed at `url`, with its folder.
    public static func clear(_ url: URL) {
        try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
    }

    /// The database locks: what was on its way out of it goes. A new database or key file
    /// waiting for its place on the home screen stays.
    public static func clearFromDatabase() {
        for item in items(in: folder) where item.lastPathComponent.hasPrefix(ofDatabase) {
            try? FileManager.default.removeItem(at: item)
        }
    }

    /// Removes what an earlier run left behind, also what `fileExporter` left in folders
    /// named by a UUID (up to 1.0 Beta 3). Nothing made in this run is touched.
    #if os(iOS)  // Elsewhere the temporary folder is not the app's own.
        public static func clearLeftovers() { clearLeftovers(in: temporary, before: started) }
    #endif

    static func clearLeftovers(in temporary: URL, before: Date) {
        let folder = temporary.appending(path: "Export", directoryHint: .isDirectory)
        let old = items(in: temporary).filter { UUID(uuidString: $0.lastPathComponent) != nil }
        for item in items(in: folder) + old {
            let values = try? item.resourceValues(forKeys: [.creationDateKey])
            guard let made = values?.creationDate, made < before else { continue }
            try? FileManager.default.removeItem(at: item)
        }
    }

    private static func items(in folder: URL) -> [URL] {
        (try? FileManager.default.contentsOfDirectory(
            at: folder, includingPropertiesForKeys: [.creationDateKey])) ?? []
    }
}

#if os(iOS)
    /// A file waiting for a place in Files.
    public struct ExportedFile: Identifiable {
        public let id = UUID()
        public let url: URL
        /// Move the file (a new database or key file) or copy it.
        public let moves: Bool

        public init(url: URL, moves: Bool) {
            self.url = url
            self.moves = moves
        }
    }

    /// The system's "save to" picker. `done` gets the new place, or nil when cancelled; the file
    /// left behind is removed either way, also when a lock takes the picker away.
    public struct ExportPicker: UIViewControllerRepresentable {
        let file: ExportedFile
        let done: @MainActor (URL?) -> Void

        public init(file: ExportedFile, done: @escaping @MainActor (URL?) -> Void) {
            self.file = file
            self.done = done
        }

        /// The system may build the picker again after a lock has removed the file, which UIKit
        /// answers with an exception: then there is nothing to show.
        public func makeUIViewController(context: Context) -> UIViewController {
            guard FileManager.default.fileExists(atPath: file.url.path(percentEncoded: false)) else {
                return UIViewController()
            }
            let picker = UIDocumentPickerViewController(forExporting: [file.url], asCopy: !file.moves)
            picker.delegate = context.coordinator
            return picker
        }

        public func updateUIViewController(_ picker: UIViewController, context: Context) {}

        public static func dismantleUIViewController(
            _ picker: UIViewController, coordinator: Coordinator
        ) {
            coordinator.finish(nil, tell: false)
        }

        public func makeCoordinator() -> Coordinator { Coordinator(file: file.url, done: done) }

        @MainActor
        public final class Coordinator: NSObject, UIDocumentPickerDelegate {
            private let file: URL
            private var done: (@MainActor (URL?) -> Void)?

            init(file: URL, done: @escaping @MainActor (URL?) -> Void) {
                self.file = file
                self.done = done
            }

            func finish(_ url: URL?, tell: Bool = true) {
                guard let done else { return }
                self.done = nil
                PhoneExport.clear(file)
                if tell { done(url) }
            }

            public func documentPicker(
                _ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]
            ) {
                finish(urls.first)
            }

            public func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
                finish(nil)
            }
        }
    }

    extension View {
        /// Shows the picker while `file` waits for a place; `done` as for `ExportPicker`.
        public func exports(
            _ file: Binding<ExportedFile?>, done: @escaping @MainActor (URL?) -> Void = { _ in }
        ) -> some View {
            sheet(item: file) { item in
                ExportPicker(file: item) { url in
                    file.wrappedValue = nil
                    done(url)
                }
                .ignoresSafeArea()
                .interactiveDismissDisabled()
            }
        }
    }
#endif
