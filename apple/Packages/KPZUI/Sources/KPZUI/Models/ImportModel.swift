// Taking entries over from another app's export, and writing one. The file that is read is
// not encrypted: it stays in memory only as long as the sheet is open and is never copied.

import Foundation
import KPZCore
import KPZPlatform
import Observation

/// The steps of an import: choose a file, see what is in it, import.
@MainActor
@Observable
public final class ImportModel {
    public enum Step: Equatable, Sendable {
        case choose
        case reading
        case ready(ImportSummary)
        case importing
        /// How many entries came in.
        case done(UInt32)
    }

    /// Why a file cannot be imported. No names or contents (rule 4).
    public enum Problem: Error, Equatable, Sendable {
        case notRecognized, encrypted, damaged, tooLarge, empty, unreadable, failed
    }

    public private(set) var step = Step.choose
    public private(set) var problem: Problem?
    @ObservationIgnored private let editor: DatabaseEditor
    @ObservationIgnored private var file: ImportFile?

    /// The core's limit; a larger file is refused before it is read.
    static let maximumSize: Int64 = 64 * 1024 * 1024

    public init(editor: DatabaseEditor) { self.editor = editor }

    public var isBusy: Bool { step == .reading || step == .importing }

    /// Entries the import would add; the others are already in the database.
    public var newEntries: UInt32 {
        guard case .ready(let summary) = step else { return 0 }
        return summary.entries - min(summary.entries, summary.alreadyHere)
    }

    public var canImport: Bool { newEntries > 0 }

    /// Reads an export the user picked and says what is in it. Nothing changes yet.
    public func read(_ url: URL) async {
        guard !isBusy else { return }
        step = .reading
        problem = nil
        file = nil
        do {
            let bytes = try await Self.contents(of: url)
            let vault = editor.vault
            let now = editor.sessionServices.now().unixSeconds
            let (read, summary) = try await offMain {
                let read = try ImportFile.read(bytes: bytes)
                return (read, try vault.importSummary(file: read, nowUnix: now))
            }
            file = read
            step = .ready(summary)
        } catch {
            problem = Self.problem(for: error)
            step = .choose
        }
    }

    /// The file could not be picked.
    public func pickingFailed() { problem = .unreadable }

    /// Adds the new entries in a group of their own, as one undo step. True when the
    /// database changed.
    @discardableResult
    public func importEntries() async -> Bool {
        guard case .ready = step, canImport, let file else { return false }
        let ready = step
        let count = newEntries
        step = .importing
        problem = nil
        do {
            let name = String(localized: "Imported", bundle: .module)
            guard try await editor.importEntries(file, named: name) else { throw Problem.failed }
            self.file = nil
            step = .done(count)
            return true
        } catch {
            problem = .failed
            step = ready
            return false
        }
    }

    private static func contents(of url: URL) async throws -> Data {
        let started = url.startAccessingSecurityScopedResource()
        defer { if started { url.stopAccessingSecurityScopedResource() } }
        let size = try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize
        guard Int64(size ?? 0) <= maximumSize else { throw Problem.tooLarge }
        return try await FileReader(maximumSize: maximumSize).read(url).data
    }

    private static func problem(for error: any Error) -> Problem {
        if let problem = error as? Problem { return problem }
        if let error = error as? ImportError {
            switch error {
            case .NotRecognized: return .notRecognized
            case .Encrypted: return .encrypted
            case .Damaged: return .damaged
            case .TooLarge: return .tooLarge
            case .Empty: return .empty
            }
        }
        return error is PlatformError ? .unreadable : .failed
    }
}

extension DatabaseEditor {
    /// Every entry outside the recycle bin as CSV. Not encrypted: the caller warns first.
    public func exportCSV() async throws -> Data {
        let vault = vault
        return try await offMain { try vault.exportCsv() }
    }
}

/// Writes a file with secrets that only this user may read.
public enum PrivateFile {
    /// Replaces what is at `url` (a save panel already asked). A failed write leaves no part
    /// of the data behind.
    public static func write(_ data: Data, to url: URL) throws {
        try write(data, to: url, flags: O_TRUNC)
    }

    /// Writes a new file; throws `CocoaError.fileWriteFileExists` when something is at `url`.
    public static func create(_ data: Data, at url: URL) throws {
        try write(data, to: url, flags: O_EXCL)
    }

    private static func write(_ data: Data, to url: URL, flags: Int32) throws {
        let descriptor = open(url.path, O_WRONLY | O_CREAT | O_NOFOLLOW | flags, 0o600)
        if descriptor < 0, errno == EEXIST { throw CocoaError(.fileWriteFileExists) }
        guard descriptor >= 0 else { throw PlatformError.writeFailed(.write) }
        let handle = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
        do {
            // A file that was already there keeps its old mode otherwise.
            guard fchmod(descriptor, 0o600) == 0 else { throw PlatformError.writeFailed(.write) }
            try handle.write(contentsOf: data)
            try handle.synchronize()
            try handle.close()
        } catch {
            try? handle.close()
            try? FileManager.default.removeItem(at: url)
            throw PlatformError.writeFailed(.write)
        }
    }
}
