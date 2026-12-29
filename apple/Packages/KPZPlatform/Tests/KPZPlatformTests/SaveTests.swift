// Safe saving, backups and the external-change watcher, on temporary files with synthetic
// bytes.

import CryptoKit
import Foundation
import Synchronization
import Testing

@testable import KPZPlatform

private struct InjectedFault: Error {}

/// Records the temporary file a writer used, so a test can check it is gone.
private final class TemporaryRecorder: Sendable {
    let urls = Mutex<[URL]>([])
    func record(_ url: URL) { urls.withLock { $0.append(url) } }
}

private let accept: @Sendable (Data) async throws -> Void = { _ in }

private func bytes(_ seed: UInt8, count: Int = 4096) -> Data {
    Data((0..<count).map { UInt8(truncatingIfNeeded: $0 &* 31 &+ Int(seed)) })
}

private func names(in dir: URL) throws -> [String] {
    try FileManager.default.contentsOfDirectory(atPath: dir.path).sorted()
}

@Test func saveReplacesVerifiesAndBacksUp() async throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("db.kdbx")
    let original = bytes(1)
    try original.write(to: file)
    let backups = BackupStore(root: dir.appendingPathComponent("Backups"))

    let snapshot = try await FileReader().read(file)
    let new = bytes(2, count: 5000)
    let seen = Mutex<Data?>(nil)
    let recorder = TemporaryRecorder()
    let writer = DatabaseFileWriter(faultInjection: nil, temporaryFileObserver: recorder.record)
    let identity = try await writer.save(
        data: new, to: file, expected: snapshot.identity,
        verify: { read in seen.withLock { $0 = read } },
        backups: BackupPolicy(store: backups, key: "test-key", keep: 3))

    #expect(try Data(contentsOf: file) == new)
    #expect(seen.withLock { $0 } == new)
    #expect(identity.size == 5000)
    #expect(identity.contentDigest == Data(SHA256.hash(data: new)))
    #expect(!identity.differs(from: try await FileReader().read(file).identity))
    #expect(try names(in: dir) == ["Backups", "db.kdbx"])
    let items = try backups.list(key: "test-key")
    #expect(items.count == 1)
    #expect(try backups.restore(items[0], key: "test-key") == original)
    for url in recorder.urls.withLock({ $0 }) {
        #expect(!FileManager.default.fileExists(atPath: url.path))
        #expect(!FileManager.default.fileExists(atPath: url.deletingLastPathComponent().path))
    }

    // A second save chains from the identity the first returned.
    let third = bytes(3)
    _ = try await writer.save(
        data: third, to: file, expected: identity, verify: accept, backups: nil)
    #expect(try Data(contentsOf: file) == third)
}

@Test(arguments: SaveStep.allCases)
func saveFailureLeavesOriginalIntact(step: SaveStep) async throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("db.kdbx")
    let original = bytes(4)
    try original.write(to: file)
    let backupRoot = dir.appendingPathComponent("Backups")
    let backups = BackupStore(root: backupRoot)
    let snapshot = try await FileReader().read(file)
    let attributesBefore = try FileManager.default.attributesOfItem(atPath: file.path)

    let recorder = TemporaryRecorder()
    let writer = DatabaseFileWriter(
        faultInjection: { if $0 == step { throw InjectedFault() } },
        temporaryFileObserver: recorder.record)
    let expected: PlatformError = step == .verify ? .verifyFailed : .writeFailed(step)
    await #expect(throws: expected) {
        try await writer.save(
            data: bytes(5), to: file, expected: snapshot.identity, verify: accept,
            backups: BackupPolicy(store: backups, key: "k", keep: 5))
    }

    #expect(try Data(contentsOf: file) == original)
    let attributesAfter = try FileManager.default.attributesOfItem(atPath: file.path)
    #expect(
        attributesAfter[.modificationDate] as? Date
            == attributesBefore[.modificationDate] as? Date)
    #expect(
        attributesAfter[.systemFileNumber] as? Int == attributesBefore[.systemFileNumber] as? Int)
    let leftover = try names(in: dir).filter { $0 != "Backups" }
    #expect(leftover == ["db.kdbx"])
    for url in recorder.urls.withLock({ $0 }) {
        #expect(!FileManager.default.fileExists(atPath: url.path))
        #expect(!FileManager.default.fileExists(atPath: url.deletingLastPathComponent().path))
    }
    // The backup is taken only right before the replace.
    let backedUp = (try? backups.list(key: "k").count) ?? 0
    #expect(backedUp == (step == .replace ? 1 : 0))
}

@Test func saveFailsWhenVerificationRejectsTheBytes() async throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("db.kdbx")
    try bytes(6).write(to: file)
    let snapshot = try await FileReader().read(file)
    await #expect(throws: PlatformError.verifyFailed) {
        try await DatabaseFileWriter().save(
            data: bytes(7), to: file, expected: snapshot.identity,
            verify: { _ in throw InjectedFault() }, backups: nil)
    }
    #expect(try Data(contentsOf: file) == bytes(6))
    #expect(try names(in: dir) == ["db.kdbx"])
}

@Test func backupFailureFailsTheSave() async throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("db.kdbx")
    try bytes(8).write(to: file)
    let snapshot = try await FileReader().read(file)
    // A plain file where the backups folder should be: the backup cannot be written.
    let blocker = dir.appendingPathComponent("blocker")
    try Data([0]).write(to: blocker)
    let policy = BackupPolicy(store: BackupStore(root: blocker), key: "k", keep: 2)
    await #expect(throws: PlatformError.writeFailed(.backup)) {
        try await DatabaseFileWriter().save(
            data: bytes(9), to: file, expected: snapshot.identity, verify: accept,
            backups: policy)
    }
    #expect(try Data(contentsOf: file) == bytes(8))

    // With backups off the same store is never touched and the save goes through.
    var off = policy
    off.keep = 0
    _ = try await DatabaseFileWriter().save(
        data: bytes(9), to: file, expected: snapshot.identity, verify: accept, backups: off)
    #expect(try Data(contentsOf: file) == bytes(9))
}

@Test func saveRefusesAChangedFileAndHandsBackTheNewBytes() async throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("db.kdbx")
    try bytes(10).write(to: file)
    let snapshot = try await FileReader().read(file)

    // Someone else writes the same size, and the date is put back: only the digest differs.
    let theirs = bytes(11)
    try theirs.write(to: file)
    try FileManager.default.setAttributes(
        [.modificationDate: snapshot.identity.modificationDate!], ofItemAtPath: file.path)

    do {
        _ = try await DatabaseFileWriter().save(
            data: bytes(12), to: file, expected: snapshot.identity, verify: accept,
            backups: nil)
        Issue.record("save over a changed file succeeded")
    } catch PlatformError.fileChanged(let newer) {
        #expect(newer.data == theirs)
        #expect(newer.identity.contentDigest == Data(SHA256.hash(data: theirs)))
        #expect("\(PlatformError.fileChanged(newer))".contains("redacted"))
        // Retrying against the newer identity (after a merge) succeeds.
        _ = try await DatabaseFileWriter().save(
            data: bytes(12), to: file, expected: newer.identity, verify: accept,
            backups: nil)
    }
    #expect(try Data(contentsOf: file) == bytes(12))

    try FileManager.default.removeItem(at: file)
    await #expect(throws: PlatformError.fileMissing) {
        try await DatabaseFileWriter().save(
            data: bytes(13), to: file, expected: snapshot.identity, verify: accept,
            backups: nil)
    }
    #expect(try names(in: dir).isEmpty)
}

@Test func saveDetectsSameSizeAndDateChangeDuringVerification() async throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("db.kdbx")
    let original = Data(repeating: 1, count: 1024 * 1024 + 1)
    let theirs = original.dropLast() + Data([2])
    try original.write(to: file)
    let date = Date(timeIntervalSince1970: 1_700_000_000)
    try FileManager.default.setAttributes([.modificationDate: date], ofItemAtPath: file.path)
    let snapshot = try await FileReader().read(file)
    do {
        _ = try await DatabaseFileWriter().save(
            data: bytes(12), to: file, expected: snapshot.identity,
            verify: { _ in
                try theirs.write(to: file, options: .atomic)
                try FileManager.default.setAttributes([.modificationDate: date], ofItemAtPath: file.path)
            }, backups: nil)
        Issue.record("Overwrote an external edit during verification")
    } catch PlatformError.fileChanged(let newer) {
        #expect(newer.data == theirs)
        #expect(newer.identity.modificationDate == snapshot.identity.modificationDate)
        #expect(newer.identity.contentDigest == Data(SHA256.hash(data: theirs)))
    }
    #expect(try Data(contentsOf: file) == theirs)
    #expect(try names(in: dir) == ["db.kdbx"])
}

@Test func createWritesANewFileAndRefusesAnExistingOne() async throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("new.kdbx")
    let data = bytes(14)
    let identity = try await DatabaseFileWriter().create(data: data, at: file, verify: accept)
    #expect(try Data(contentsOf: file) == data)
    #expect(identity.contentDigest == Data(SHA256.hash(data: data)))
    #expect(!identity.differs(from: try await FileReader().read(file).identity))

    await #expect(throws: PlatformError.fileExists) {
        try await DatabaseFileWriter().create(data: bytes(15), at: file, verify: accept)
    }
    #expect(try Data(contentsOf: file) == data)

    // A file that appears between the check and the move is not replaced either.
    let racing = dir.appendingPathComponent("race.kdbx")
    let writer = DatabaseFileWriter(faultInjection: { step in
        if step == .replace { try Data([9]).write(to: racing) }
    })
    await #expect(throws: PlatformError.fileExists) {
        try await writer.create(data: bytes(16), at: racing, verify: accept)
    }
    #expect(try Data(contentsOf: racing) == Data([9]))
    #expect(try names(in: dir) == ["new.kdbx", "race.kdbx"])
}

@Test(arguments: [SaveStep.write, .sync, .readBack, .verify, .replace])
func createFailureLeavesNothing(step: SaveStep) async throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let recorder = TemporaryRecorder()
    let writer = DatabaseFileWriter(
        faultInjection: { if $0 == step { throw InjectedFault() } },
        temporaryFileObserver: recorder.record)
    await #expect(throws: (any Error).self) {
        try await writer.create(
            data: bytes(17), at: dir.appendingPathComponent("new.kdbx"), verify: accept)
    }
    #expect(try names(in: dir).isEmpty)
    for url in recorder.urls.withLock({ $0 }) {
        #expect(!FileManager.default.fileExists(atPath: url.deletingLastPathComponent().path))
    }
}

// MARK: - Backups

@Test func backupRotationKeepsTheNewest() throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let store = BackupStore(root: dir)
    let start = Date(timeIntervalSince1970: 1_800_000_000)
    for i in 0..<6 {
        try store.add(Data([UInt8(i)]), key: "abc", keep: 3, now: start + Double(i))
    }
    // Two in the same millisecond get distinct names, in order.
    try store.add(Data([6]), key: "abc", keep: 3, now: start + 6)
    try store.add(Data([7]), key: "abc", keep: 3, now: start + 6)
    let items = try store.list(key: "abc")
    #expect(items.count == 3)
    let restored = try items.map { try store.restore($0, key: "abc") }
    #expect(restored == [Data([7]), Data([6]), Data([5])])
    #expect(items.allSatisfy { $0.id.hasSuffix(".kdbx") && $0.size == 1 })
    #expect(items[2].date == start + 5)

    try store.add(Data([8]), key: "other", keep: 1)
    #expect(store.keys() == ["abc", "other"])
    try store.add(Data([9]), key: "abc", keep: 0)  // off: nothing added
    #expect(try store.list(key: "abc").count == 3)
    try store.deleteAll(key: "abc")
    #expect(try store.list(key: "abc").isEmpty)
    #expect(store.keys() == ["other"])
    try store.deleteAll()
    #expect(store.keys().isEmpty)
}

@Test func backupKeysAreValidated() throws {
    let store = BackupStore(root: try makeTemporaryDirectory())
    defer { try? FileManager.default.removeItem(at: store.root) }
    for bad in ["", "../x", "a/b", "name.kdbx", String(repeating: "a", count: 129)] {
        #expect(!BackupStore.isValidKey(bad))
        #expect(throws: PlatformError.writeFailed(.backup)) {
            try store.add(Data([1]), key: bad, keep: 1)
        }
    }
    #expect(BackupStore.isValidKey(UUID().uuidString))
    #expect(throws: PlatformError.notFound) {
        try store.restore(BackupItem(id: "../../etc", date: Date(), size: 0), key: "abc")
    }
}

// MARK: - External changes

private actor EventLog {
    var events: [FileChangeEvent] = []
    func append(_ event: FileChangeEvent) { events.append(event) }
}

@Test func watcherReportsExternalWritesButNotOwnSaves() async throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("db.kdbx")
    try bytes(20).write(to: file)

    let watcher = FileChangeWatcher(url: file, coalescing: 1.0)
    watcher.start()
    defer { watcher.stop() }
    let log = EventLog()
    let listener = Task {
        for await event in watcher.events { await log.append(event) }
    }
    defer { listener.cancel() }

    // Our own save, through the watcher's coordinator: not reported.
    let snapshot = try await FileReader().read(file)
    _ = try await DatabaseFileWriter().save(
        data: bytes(21), to: file, expected: snapshot.identity, verify: accept,
        backups: nil, presenter: watcher)
    try await Task.sleep(for: .seconds(1))
    #expect(await log.events.isEmpty)

    // Another writer (no presenter): reported once for a burst. The system delivers each
    // change notice about half a second after the write, and the next writer waits for it.
    for seed in UInt8(22)...24 {
        var error: NSError?
        NSFileCoordinator(filePresenter: nil).coordinate(
            writingItemAt: file, options: .forReplacing, error: &error
        ) { url in
            try? bytes(seed).write(to: url, options: .atomic)
        }
        #expect(error == nil)
    }
    var waited = 0
    while await log.events.isEmpty, waited < 50 {
        try await Task.sleep(for: .milliseconds(100))
        waited += 1
    }
    try await Task.sleep(for: .milliseconds(500))
    #expect(await log.events == [.changed])
}

@Test func watcherReportsMovesAndStops() async throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("db.kdbx")
    try bytes(30).write(to: file)
    let watcher = FileChangeWatcher(url: file)
    watcher.start()
    let moved = dir.appendingPathComponent("moved.kdbx")
    var error: NSError?
    let coordinator = NSFileCoordinator(filePresenter: nil)
    coordinator.coordinate(
        writingItemAt: file, options: .forMoving, writingItemAt: moved, options: .forReplacing,
        error: &error
    ) { from, to in
        try? FileManager.default.moveItem(at: from, to: to)
        coordinator.item(at: from, didMoveTo: to)
    }
    var iterator = watcher.events.makeAsyncIterator()
    let event = await iterator.next()
    #expect(event == .moved(moved))
    #expect(watcher.presentedItemURL == moved)
    watcher.stop()
    #expect(await iterator.next() == nil)
}

@Test func watcherReportsDeletion() async throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("db.kdbx")
    try bytes(40).write(to: file)
    let watcher = FileChangeWatcher(url: file, coalescing: 0.1)
    watcher.start()
    defer { watcher.stop() }
    var error: NSError?
    NSFileCoordinator(filePresenter: nil).coordinate(
        writingItemAt: file, options: .forDeleting, error: &error
    ) { url in
        try? FileManager.default.removeItem(at: url)
    }
    var iterator = watcher.events.makeAsyncIterator()
    #expect(await iterator.next() == .deleted)
}

// MARK: - Settings

@MainActor
@Test func settingsSaveAndBackupDefaultsAndClamp() {
    let defaults = freshDefaults()
    let settings = AppSettings(defaults: defaults)
    #expect(settings.autoSave)
    #expect(settings.backupCount == 10)
    settings.autoSave = false
    settings.backupCount = 500
    #expect(settings.backupCount == 100)
    settings.backupCount = -3
    #expect(settings.backupCount == 0)
    settings.backupCount = 4
    let reread = AppSettings(defaults: defaults)
    #expect(!reread.autoSave)
    #expect(reread.backupCount == 4)
    defaults.set(1000, forKey: AppSettings.Key.backupCount.rawValue)
    #expect(AppSettings(defaults: defaults).backupCount == 100)
}

@Test func aCopyWrittenAfterTheClockWentBackIsKept() throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let store = BackupStore(root: dir)
    let start = Date(timeIntervalSince1970: 1_800_000_000)
    for i in 0..<3 {
        try store.add(Data([UInt8(i)]), key: "abc", keep: 3, now: start + Double(i))
    }
    try store.add(Data([9]), key: "abc", keep: 3, now: start - 3600)
    let restored = try store.list(key: "abc").map { try store.restore($0, key: "abc") }
    #expect(restored.contains(Data([9])))
    #expect(restored.count == 3)
}

@Test func saveRefusesBytesLargerThanTheReaderAccepts() async throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("db.kdbx")
    try bytes(1, count: 100).write(to: file)
    let snapshot = try await FileReader().read(file)
    let writer = DatabaseFileWriter(maximumSize: 1000)
    await #expect(throws: PlatformError.writeFailed(.write)) {
        _ = try await writer.save(
            data: bytes(2, count: 2000), to: file, expected: snapshot.identity,
            verify: accept, backups: nil)
    }
    #expect(try Data(contentsOf: file) == bytes(1, count: 100))
}

@Test func aReadOnlyFileIsRefusedAsAccessDeniedBeforeAnythingIsWritten() async throws {
    let dir = try makeTemporaryDirectory()
    defer {
        try? FileManager.default.setAttributes(
            [.posixPermissions: 0o600], ofItemAtPath: dir.appendingPathComponent("db.kdbx").path)
        try? FileManager.default.removeItem(at: dir)
    }
    let file = dir.appendingPathComponent("db.kdbx")
    try bytes(1).write(to: file)
    let snapshot = try await FileReader().read(file)
    try FileManager.default.setAttributes([.posixPermissions: 0o400], ofItemAtPath: file.path)
    let backups = BackupStore(root: dir.appendingPathComponent("Backups"))
    let recorder = TemporaryRecorder()
    let writer = DatabaseFileWriter(faultInjection: nil, temporaryFileObserver: recorder.record)
    await #expect(throws: PlatformError.accessDenied) {
        _ = try await writer.save(
            data: bytes(2), to: file, expected: snapshot.identity, verify: accept,
            backups: BackupPolicy(store: backups, key: "k", keep: 3))
    }
    #expect(try Data(contentsOf: file) == bytes(1))
    // Refused at the check: no temporary file, no backup.
    #expect(recorder.urls.withLock { $0 }.isEmpty)
    #expect(((try? backups.list(key: "k")) ?? []).isEmpty)
}

@Test(arguments: [
    CocoaError(.fileWriteNoPermission) as any Error,
    NSError(domain: NSPOSIXErrorDomain, code: Int(EPERM)),
    NSError(domain: NSPOSIXErrorDomain, code: Int(EACCES)),
    NSError(
        domain: NSCocoaErrorDomain, code: CocoaError.fileWriteUnknown.rawValue,
        userInfo: [NSUnderlyingErrorKey: NSError(domain: NSPOSIXErrorDomain, code: Int(EACCES))]),
])
func aReplaceWithoutPermissionIsAccessDenied(error: any Error) async throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("db.kdbx")
    try bytes(3).write(to: file)
    let snapshot = try await FileReader().read(file)
    let writer = DatabaseFileWriter(faultInjection: { if $0 == .replace { throw error } })
    await #expect(throws: PlatformError.accessDenied) {
        _ = try await writer.save(
            data: bytes(4), to: file, expected: snapshot.identity, verify: accept, backups: nil)
    }
    #expect(try Data(contentsOf: file) == bytes(3))
    // Other failures keep naming their step.
    #expect(!DatabaseFileWriter.isPermissionDenied(CocoaError(.fileWriteOutOfSpace)))
}

@Test func unavailableBackupFolderIsNotAnEmptyStore() throws {
    let url = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    let store = BackupStore(root: url)
    #expect(try store.availableKeys().isEmpty)
    try Data([0]).write(to: url)
    defer { try? FileManager.default.removeItem(at: url) }
    #expect(throws: PlatformError.readFailed) { try store.availableKeys() }
}

@Test func aFullDiskIsNamed() async throws {
    let dir = try makeTemporaryDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("db.kdbx")
    let original = bytes(1)
    try original.write(to: file)
    let snapshot = try await FileReader().read(file)
    let full: [any Error] = [
        NSError(domain: NSPOSIXErrorDomain, code: Int(ENOSPC)), CocoaError(.fileWriteOutOfSpace),
        NSError(domain: NSCocoaErrorDomain, code: 512, userInfo: [
            NSUnderlyingErrorKey: NSError(domain: NSPOSIXErrorDomain, code: Int(EDQUOT))
        ]),
    ]
    for error in full {
        #expect(DatabaseFileWriter.isDiskFull(error))
    }
    let writer = DatabaseFileWriter(faultInjection: {
        if $0 == .write { throw NSError(domain: NSPOSIXErrorDomain, code: Int(ENOSPC)) }
    })
    await #expect(throws: PlatformError.diskFull) {
        try await writer.save(
            data: bytes(5), to: file, expected: snapshot.identity, verify: { _ in }, backups: nil)
    }
    #expect(try Data(contentsOf: file) == original)
}
