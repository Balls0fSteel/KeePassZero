// Bookmarks and coordinated reads, on temporary files.

import CryptoKit
import Foundation
import Testing

@testable import KPZPlatform

@Test func fileReaderReadsBytesAndIdentity() async throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("sample.bin")
    let bytes = Data((0..<1000).map { UInt8($0 % 251) })
    try bytes.write(to: file)

    let reader = FileReader()
    let snapshot = try await reader.read(file)
    #expect(snapshot.data == bytes)
    #expect(snapshot.identity.size == 1000)
    #expect(snapshot.identity.contentDigest == Data(SHA256.hash(data: bytes)))

    let identity = try reader.identity(of: file)
    #expect(identity.size == 1000)
    #expect(identity.contentDigest == nil)
    #expect(identity.modificationDate == snapshot.identity.modificationDate)
    #expect(!identity.differs(from: snapshot.identity))

    try Data(bytes.reversed()).write(to: file)
    let changed = try await reader.read(file)
    #expect(changed.identity.differs(from: snapshot.identity))
}

/// The read never takes more than the size taken before it: a file longer or shorter than
/// that (grown or replaced meanwhile) is refused.
@Test func fileReaderReadsExactlyTheExpectedSize() throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("sample.bin")
    try Data(repeating: 7, count: 100).write(to: file)
    #expect(try FileReader.readExactly(file, size: 100).count == 100)
    #expect(throws: PlatformError.readFailed) { try FileReader.readExactly(file, size: 40) }
    #expect(throws: PlatformError.readFailed) { try FileReader.readExactly(file, size: 140) }
    #expect(throws: PlatformError.readFailed) {
        try FileReader.readExactly(dir.appendingPathComponent("missing"), size: 1)
    }
}

@Test func fileIdentityComparison() {
    let date = Date(timeIntervalSince1970: 100)
    let a = FileIdentity(size: 1, modificationDate: date, contentDigest: Data([1]))
    #expect(!a.differs(from: FileIdentity(size: 1, modificationDate: date)))
    #expect(a.differs(from: FileIdentity(size: 2, modificationDate: date)))
    #expect(a.differs(from: FileIdentity(size: 1, modificationDate: nil)))
    #expect(
        a.differs(from: FileIdentity(size: 1, modificationDate: date, contentDigest: Data([2]))))
}

@Test func fileReaderRefusesLargeMissingAndDirectories() async throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("big.bin")
    try Data(count: 100).write(to: file)

    await #expect(throws: PlatformError.readFailed) {
        try await FileReader(maximumSize: 99).read(file)
    }
    #expect(try await FileReader(maximumSize: 100).read(file).data.count == 100)
    await #expect(throws: PlatformError.readFailed) {
        try await FileReader().read(dir.appendingPathComponent("missing.bin"))
    }
    await #expect(throws: PlatformError.readFailed) { try await FileReader().read(dir) }
    #expect(throws: PlatformError.readFailed) {
        try FileReader().identity(of: dir.appendingPathComponent("missing.bin"))
    }
}

@Test func bookmarkRoundTripAndAccess() throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("db.kdbx")
    try Data([1, 2, 3]).write(to: file)

    let store = BookmarkStore()
    let bookmark = try store.makeBookmark(for: file)
    let resolved = try store.resolve(bookmark)
    #expect(resolved.url.resolvingSymlinksInPath() == file.resolvingSymlinksInPath())

    // Follows a rename.
    let moved = dir.appendingPathComponent("renamed.kdbx")
    try FileManager.default.moveItem(at: file, to: moved)
    let (url, _) = try store.refreshIfStale(bookmark)
    #expect(url.resolvingSymlinksInPath() == moved.resolvingSymlinksInPath())

    let bytes = try store.withAccess(to: url) { try Data(contentsOf: url) }
    #expect(bytes == Data([1, 2, 3]))
}

@Test func bookmarkErrors() throws {
    let store = BookmarkStore()
    #expect(throws: PlatformError.bookmarkFailed) { try store.resolve(Data("junk".utf8)) }
    let missing = FileManager.default.temporaryDirectory
        .appendingPathComponent("KPZPlatformTests-missing-\(UUID().uuidString)")
    #expect(throws: PlatformError.bookmarkFailed) { try store.makeBookmark(for: missing) }
    // Outside the sandbox the system opens a scope for any URL, so `accessDenied` (a
    // sandboxed app without a grant) cannot be shown here; the body's own error comes back.
    #expect(throws: (any Error).self) {
        try store.withAccess(to: missing) { try Data(contentsOf: missing) }
    }
}

@Test func writeAccessTellsLockedFilesFromWritableOnes() throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("db.kdbx")
    try Data([1, 2, 3]).write(to: file)
    #expect(FileWriteAccess.of(file) == .writable)

    // Finder's Locked: refused for everyone, choosing the file again would not help.
    try FileManager.default.setAttributes([.immutable: true], ofItemAtPath: file.path)
    #expect(FileWriteAccess.of(file) == .lockedFile)
    try FileManager.default.setAttributes([.immutable: false], ofItemAtPath: file.path)

    // No write permission for the owner.
    try FileManager.default.setAttributes([.posixPermissions: 0o444], ofItemAtPath: file.path)
    #expect(FileWriteAccess.of(file) == .lockedFile)
    try FileManager.default.setAttributes([.posixPermissions: 0o644], ofItemAtPath: file.path)

    // A file that is not there cannot be fixed by choosing it again either.
    #expect(FileWriteAccess.of(dir.appendingPathComponent("gone.kdbx")) == .lockedFile)
    // `.readOnlyGrant` needs a sandbox; the signed app's hand check covers it.
}

@MainActor
@Test func databasesOfOneNameAreToldApartByTheirFolders() throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    func recent(_ folder: String, _ name: String) throws -> RecentDatabase {
        let parent = dir.appendingPathComponent(folder)
        try FileManager.default.createDirectory(at: parent, withIntermediateDirectories: true)
        let file = parent.appendingPathComponent("\(name).kdbx")
        try Data([1]).write(to: file)
        let bookmark = try file.bookmarkData()
        // Also for a file that is gone.
        try FileManager.default.removeItem(at: file)
        return RecentDatabase(displayName: name, bookmark: bookmark)
    }
    let items = [try recent("Home", "demo"), try recent("Work", "demo"), try recent("Work", "other")]
    #expect(items.foldersOfRepeatedNames == [items[0].id: "Home", items[1].id: "Work"])
}
