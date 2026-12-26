// The AutoFill extension's model (M6) against real fixtures: database list, unlock (password,
// Touch ID, refusals), ranking by URL match, password and one-time-code fills, locking; and
// the app side that shares bookmarks with the extension.

import Foundation
import KPZCore
import KPZPlatform
import Synchronization
import Testing

@testable import KPZUI

/// Reads and writes the file whose path is the plain shared bookmark (as `FakeFileAccess`
/// makes them). Writes go through the real `DatabaseFileWriter`; `failVerify` makes the
/// verification of the bytes read back fail, as a damaged write would.
struct FakeAutoFillFiles: AutoFillFileAccess {
    var failVerify = false
    /// Holds each save back until opened (to act while a save runs).
    var gate: SaveGate?

    private func url(_ reference: SharedFileReference) throws -> URL {
        guard let plain = reference.plain else { throw PlatformError.accessDenied }
        let url = URL(filePath: String(decoding: plain, as: UTF8.self))
        guard FileManager.default.fileExists(atPath: url.path) else {
            throw PlatformError.accessDenied
        }
        return url
    }

    func read(_ reference: SharedFileReference) async throws -> FileSnapshot {
        try await FileReader().read(url(reference))
    }

    func save(
        _ data: Data, to reference: SharedFileReference, expected: FileIdentity,
        verify: @escaping @Sendable (Data) async throws -> Void, backups: BackupPolicy?
    ) async throws -> FileIdentity {
        let failVerify = failVerify
        await gate?.pass()
        return try await DatabaseFileWriter().save(
            data: data, to: url(reference), expected: expected,
            verify: { read in
                if failVerify { throw VaultError.SaveFailed }
                try await verify(read)
            },
            backups: backups)
    }
}

/// A gate a save waits at until `open()`; `entered` turns true when one waits.
final class SaveGate: Sendable {
    private let state = Mutex<(entered: Bool, open: Bool)>((false, false))
    var entered: Bool { state.withLock { $0.entered } }
    func open() { state.withLock { $0.open = true } }
    func pass() async {
        state.withLock { $0.entered = true }
        while !state.withLock({ $0.open }) { try? await Task.sleep(for: .milliseconds(5)) }
    }
}

@MainActor
struct AutoFillHarness {
    let model: AutoFillModel
    let settings: AppSettings
    let store: InMemoryQuickUnlockStore
    let database: RecentDatabase
    var results: [AutoFillResult] { box.results }
    var cancels: Int { box.cancels }
    private let box: ResultBox

    final class ResultBox {
        var results: [AutoFillResult] = []
        var cancels = 0
    }

    init(
        fixture: String = otpFixture, quickUnlockPassword: String = otpPassword,
        extra: [RecentDatabase] = [], now: Date = Date(unixSeconds: 59),
        budget: UInt64 = AutoFillLimits.argon2MemoryBudget, quickUnlockSkipsKdf: Bool = true
    ) {
        let suite = "KPZUITests.autofill.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defaults.removePersistentDomain(forName: suite)
        settings = AppSettings(defaults: defaults)
        store = InMemoryQuickUnlockStore(isAvailable: true, now: { now })
        let path = Data(fixtureURL(fixture).path.utf8)
        database = RecentDatabase(
            displayName: "Fixture", bookmark: path, shared: SharedFileReference(plain: path))
        model = AutoFillModel(
            settings: settings, databases: [database] + extra, quickUnlockStore: store,
            quickUnlockClient: FakeQuickUnlockClient(
                password: quickUnlockPassword, skipsKdf: quickUnlockSkipsKdf),
            files: FakeAutoFillFiles(), now: { now }, argon2Budget: { budget })
        let box = ResultBox()
        self.box = box
        model.onComplete = { box.results.append($0) }
        model.onCancel = { box.cancels += 1 }
    }

    func unlock(password: String = otpPassword) async {
        model.unlockForm.password = password
        await model.unlock()
    }

    /// Quick unlock on for the database, with material from a full unlock at `at`.
    func storeQuickUnlock(at date: Date) throws {
        settings.setQuickUnlockEnabled(true, for: database.id)
        settings.markQuickUnlockStored(for: database.id, fullUnlock: date)
        try store.store(
            blob: QuickUnlockEnvelope(
                storedAt: date, material: Data(("material:" + otpPassword).utf8)
            ).blob,
            for: database.id)
    }
}

// MARK: - Pure parts

@Test func serviceIdentifiersBecomeMatchURLs() {
    #expect(AutoFillService(identifier: "example.com", isURL: false).matchURL == "https://example.com/")
    #expect(
        AutoFillService(identifier: "https://login.example.com/a", isURL: true).matchURL
            == "https://login.example.com/a")
    #expect(AutoFillService(identifier: "  ", isURL: false).matchURL == nil)
}

@Test func rankingKeepsTheBestLevelAndSortsByIt() {
    let best = AutoFillRanking.bestLevels([
        [UrlMatch(entryId: "a", level: .domain), UrlMatch(entryId: "b", level: .host)],
        [UrlMatch(entryId: "a", level: .exact), UrlMatch(entryId: "b", level: .domain)],
    ])
    #expect(best == ["a": .exact, "b": .host])

    let rows = [
        AutoFillEntry(id: "1", title: "Zeta", userName: "", url: "", match: nil),
        AutoFillEntry(id: "2", title: "Beta", userName: "", url: "", match: .domain),
        AutoFillEntry(id: "3", title: "Alpha", userName: "", url: "", match: .domain),
        AutoFillEntry(id: "4", title: "Gamma", userName: "", url: "", match: .exact),
        AutoFillEntry(id: "5", title: "Alpha", userName: "", url: "", match: nil),
    ]
    let (suggested, others) = AutoFillRanking.split(rows)
    #expect(suggested.map(\.id) == ["4", "3", "2"])
    #expect(others.map(\.id) == ["5", "1"])
}

@Test func resultsPrintRedacted() {
    let result = AutoFillResult.password(user: "alice", password: "sentinel")
    #expect(!"\(result)".contains("sentinel"))
    #expect(!String(reflecting: result).contains("sentinel"))
}

// MARK: - Model

@MainActor
@Test func databasesWithoutSharedBookmarksAreLeftOut() {
    let unshared = RecentDatabase(displayName: "Local only", bookmark: Data([1]))
    let harness = AutoFillHarness(extra: [unshared])
    #expect(harness.model.databases.map(\.id) == [harness.database.id])
    // One database: the request goes straight to its unlock form.
    harness.model.begin(mode: .password, services: [])
    #expect(harness.model.phase == .locked)
    #expect(harness.model.selected?.id == harness.database.id)
}

@MainActor
@Test func noDatabasesWhileTheRecentListIsOff() {
    let suite = "KPZUITests.autofill.\(UUID().uuidString)"
    let defaults = UserDefaults(suiteName: suite)!
    let settings = AppSettings(defaults: defaults)
    settings.recentListEnabled = false
    let path = Data(fixtureURL(otpFixture).path.utf8)
    let model = AutoFillModel(
        settings: settings,
        databases: [RecentDatabase(displayName: "x", bookmark: path, shared: SharedFileReference(plain: path))],
        quickUnlockStore: InMemoryQuickUnlockStore(), quickUnlockClient: CoreQuickUnlockClient(),
        files: FakeAutoFillFiles(), now: { .now })
    #expect(model.databases.isEmpty)
    defaults.removePersistentDomain(forName: suite)
}

@MainActor
@Test func passwordFillRanksTheMatchingEntryFirstAndLocksAfter() async throws {
    let harness = AutoFillHarness()
    let model = harness.model
    model.begin(mode: .password, services: [AutoFillService(identifier: "login.example.com", isURL: false)])
    await harness.unlock()
    #expect(model.phase == .unlocked)
    #expect(model.isUnlocked)
    let first = try #require(model.suggested.first)
    #expect(first.userName == "alice@example.com")
    #expect(first.match != nil)
    // Every listed entry can fill a password.
    #expect(!(model.suggested + model.others).isEmpty)

    model.choose(first)
    #expect(harness.results == [.password(user: "alice@example.com", password: "sentinel-pw-7Q2x")])
    #expect(model.phase == .locked)
    #expect(!model.isUnlocked)
    #expect(model.suggested.isEmpty && model.others.isEmpty)
    #expect(model.fill(entryID: first.id) == nil)
}

@MainActor
@Test func referencesAreResolvedWhenFilling() async throws {
    let harness = AutoFillHarness()
    harness.model.begin(mode: .password, services: [])
    await harness.unlock()
    let reference = try #require(
        (harness.model.suggested + harness.model.others).first { $0.title == "Reference" })
    harness.model.choose(reference)
    #expect(harness.results == [.password(user: "alice@example.com", password: "sentinel-pw-7Q2x")])
}

@MainActor
@Test func searchFiltersTheList() async {
    let harness = AutoFillHarness()
    harness.model.begin(mode: .password, services: [])
    await harness.unlock()
    let all = harness.model.others.count
    harness.model.searchText = "Reference"
    #expect(harness.model.others.map(\.title) == ["Reference"])
    harness.model.searchText = ""
    #expect(harness.model.others.count == all)
}

@MainActor
@Test func oneTimeCodeFillListsOnlyCodesAndGivesTheCurrentOne() async throws {
    let harness = AutoFillHarness()
    let model = harness.model
    model.begin(mode: .oneTimeCode, services: [AutoFillService(identifier: "https://login.example.com/", isURL: true)])
    await harness.unlock()
    let rows = model.suggested + model.others
    #expect(rows.count >= 4)
    #expect(!rows.contains { $0.title == "Reference" })
    let sha1 = try #require(model.suggested.first)
    #expect(sha1.userName == "alice@example.com")
    model.choose(sha1)
    #expect(harness.results == [.oneTimeCode("94287082")])
}

@MainActor
@Test func wrongPasswordShowsWhyAndStaysLocked() async {
    let harness = AutoFillHarness()
    harness.model.begin(mode: .password, services: [])
    await harness.unlock(password: "nope")
    #expect(harness.model.phase == .locked)
    #expect(harness.model.unlockForm.failure == .wrongKey)
    // There is nothing to choose a key file with here.
    #expect(harness.model.unlockForm.errorMessage == "Wrong password or key file.")
    #expect(harness.model.unlockForm.password.isEmpty)
}

@MainActor
@Test func argon2AboveTheBudgetIsRefusedForPasswords() async {
    let harness = AutoFillHarness(budget: 0)
    harness.model.begin(mode: .password, services: [])
    await harness.unlock()
    #expect(harness.model.phase == .locked)
    #expect(harness.model.unlockForm.failure == .unlockInApp)
}

@MainActor
@Test func unreachableFileAsksToOpenItInTheApp() async {
    let harness = AutoFillHarness(fixture: "does-not-exist.kdbx")
    harness.model.begin(mode: .password, services: [])
    await harness.unlock()
    #expect(harness.model.unlockForm.failure == .openInAppFirst)
}

@MainActor
@Test func touchIDUnlocksWithStoredMaterialAndRespectsTheExpiry() async throws {
    let now = Date(unixSeconds: 1_700_000_000)
    let harness = AutoFillHarness(now: now)
    let id = harness.database.id
    // As the app leaves it: quick unlock on, material from a full unlock a day ago.
    let fullUnlock = now.addingTimeInterval(-86_400)
    harness.settings.setQuickUnlockEnabled(true, for: id)
    harness.settings.markQuickUnlockStored(for: id, fullUnlock: fullUnlock)
    let material = Data(("material:" + otpPassword).utf8)
    try harness.store.store(
        blob: QuickUnlockEnvelope(storedAt: fullUnlock, material: material).blob, for: id)

    harness.model.begin(mode: .password, services: [])
    #expect(harness.model.unlockForm.canQuickUnlock)
    await harness.model.quickUnlock()
    #expect(harness.model.phase == .unlocked)
    harness.model.lock()
    #expect(harness.model.phase == .locked)

    // Expired material (older than the setting allows) is refused with a message.
    harness.settings.quickUnlockDays = 1
    harness.model.select(harness.database)
    #expect(!harness.model.unlockForm.canQuickUnlock)
    harness.model.unlockForm.canQuickUnlock = true  // a stale button press
    await harness.model.quickUnlock()
    #expect(harness.model.phase == .locked)
    #expect(harness.model.unlockForm.failure == .quickUnlockExpired)
    // The extension never removes or renews what the app stored.
    #expect(try harness.store.storedDate(for: id) != nil)
}

@MainActor
@Test func cancelLocksAndTellsTheExtension() async {
    let harness = AutoFillHarness()
    harness.model.begin(mode: .password, services: [])
    await harness.unlock()
    harness.model.cancel()
    #expect(harness.cancels == 1)
    #expect(!harness.model.isUnlocked)
    #expect(harness.results.isEmpty)
}

// MARK: - App side

@MainActor
@Test func theAppSharesBookmarksOnlyWithAnAppGroup() async {
    let plain = TestApp()
    plain.app.open(url: fixtureURL(fastFixture))
    #expect(plain.app.recents.items.first?.shared == nil)

    let shared = TestApp()
    shared.app.sharesWithExtension = true
    shared.app.open(url: fixtureURL(fastFixture))
    let item = shared.app.recents.items.first
    #expect(item?.shared?.plain == Data(fixtureURL(fastFixture).path.utf8))

    // At launch every recent entry gets fresh ones.
    shared.app.recents.updateShared(id: item!.id, database: nil, keyFile: nil)
    shared.app.refreshSharedBookmarks()
    #expect(shared.app.recents.items.first?.shared != nil)
}

// MARK: - Review fixes

@MainActor
@Test func touchIDIsHeldToTheBudgetWhenItsMaterialWouldRunTheKdf() async throws {
    let now = Date(unixSeconds: 1_700_000_000)
    // The otp fixture uses Argon2id: above a budget of 0.
    let deriving = AutoFillHarness(now: now, budget: 0, quickUnlockSkipsKdf: false)
    try deriving.storeQuickUnlock(at: now)
    deriving.model.begin(mode: .password, services: [])
    await deriving.model.quickUnlock()
    #expect(deriving.model.phase == .locked)
    #expect(deriving.model.unlockForm.failure == .unlockInApp)

    let skipping = AutoFillHarness(now: now, budget: 0, quickUnlockSkipsKdf: true)
    try skipping.storeQuickUnlock(at: now)
    skipping.model.begin(mode: .password, services: [])
    await skipping.model.quickUnlock()
    #expect(skipping.model.phase == .unlocked)
}

@MainActor
@Test func theUnlockFormOffersTouchIDOnceByItself() async throws {
    let now = Date(unixSeconds: 1_700_000_000)
    let harness = AutoFillHarness(now: now)
    try harness.storeQuickUnlock(at: now)
    harness.model.begin(mode: .password, services: [])
    await harness.model.unlockFormAppeared()
    #expect(harness.model.phase == .unlocked)
    harness.model.lock()
    // Shown again in the same request (after a failure, or back from another database):
    // the user presses the button instead.
    await harness.model.unlockFormAppeared()
    #expect(harness.model.phase == .locked)
    // A new request offers it again.
    harness.model.begin(mode: .password, services: [])
    await harness.model.unlockFormAppeared()
    #expect(harness.model.phase == .unlocked)
}

@MainActor
@Test func noTouchIDOfferWithoutQuickUnlock() async {
    let harness = AutoFillHarness()
    harness.model.begin(mode: .password, services: [])
    #expect(!harness.model.unlockForm.canQuickUnlock)
    await harness.model.unlockFormAppeared()
    #expect(harness.model.phase == .locked)
    #expect(harness.model.unlockForm.failure == nil)
}

@MainActor
@Test func fillErrorsNameWhatIsMissing() async throws {
    let harness = AutoFillHarness()
    harness.model.begin(mode: .password, services: [])
    await harness.unlock()
    harness.model.choose(
        AutoFillEntry(id: "no-such-entry", title: "", userName: "", url: "", match: nil))
    #expect(harness.model.fillError == "This entry has no password to fill.")
    harness.model.begin(mode: .oneTimeCode, services: [])
    harness.model.choose(
        AutoFillEntry(id: "no-such-entry", title: "", userName: "", url: "", match: nil))
    #expect(harness.model.fillError == "This entry has no one-time code.")
    #expect(harness.results.isEmpty)
}

@MainActor
@Test func returnInTheSearchFieldPicksTheBestMatch() async throws {
    let harness = AutoFillHarness()
    harness.model.begin(
        mode: .password, services: [AutoFillService(identifier: "login.example.com", isURL: false)])
    await harness.unlock()
    let first = try #require(harness.model.suggested.first)
    #expect(harness.model.chooseFirst())
    #expect(harness.results.count == 1)
    #expect(first.userName == "alice@example.com")
}

@MainActor
@Test func theRecentListBeingOffIsSaid() {
    let suite = "KPZUITests.autofill.\(UUID().uuidString)"
    let defaults = UserDefaults(suiteName: suite)!
    defer { defaults.removePersistentDomain(forName: suite) }
    let settings = AppSettings(defaults: defaults)
    settings.recentListEnabled = false
    let model = AutoFillModel(
        settings: settings, databases: [], quickUnlockStore: InMemoryQuickUnlockStore(),
        quickUnlockClient: CoreQuickUnlockClient(), files: FakeAutoFillFiles(), now: { .now })
    #expect(model.recentListOff)
    #expect(!AutoFillHarness().model.recentListOff)
}

// MARK: - Hardware-key databases (review R7)

@MainActor
@Test func aHardwareKeyDatabaseSaysItNeedsItsKeyInsteadOfAWrongPassword() async {
    let harness = AutoFillHarness()
    harness.settings.setHardwareKeySlot(2, for: harness.database.id)
    harness.model.begin(mode: .password, services: [])
    harness.model.select(harness.database)
    #expect(harness.model.selectedNeedsHardwareKey)
    #expect(
        harness.model.unlockForm.errorMessage
            == "This database needs its hardware key. Open it in KeePassZero.")
    #expect(!harness.model.unlockForm.canQuickUnlock)
    // A typed password is not tried: no wrong-password message, nothing unlocked.
    await harness.unlock(password: "anything")
    #expect(harness.model.phase == .locked)
    #expect(harness.model.unlockForm.failure == .needsHardwareKey)
    #expect(harness.model.unlockForm.password.isEmpty)
}

@MainActor
@Test func aDatabaseWithoutAKeyStillUnlocksAndRegistrationSkipsKeyDatabases() async {
    let harness = AutoFillHarness()
    harness.model.begin(mode: .password, services: [])
    harness.model.select(harness.database)
    #expect(!harness.model.selectedNeedsHardwareKey)
    #expect(harness.model.choosableDatabases.count == 1)
    harness.settings.setHardwareKeySlot(1, for: harness.database.id)
    // Only a passkey registration (which must save) leaves such a database out.
    #expect(harness.model.choosableDatabases.count == 1)
    harness.model.begin(
        mode: .passkeyRegistration, services: [AutoFillService(identifier: "example.com", isURL: false)])
    #expect(harness.model.choosableDatabases.isEmpty)
    #expect(!harness.model.databases.isEmpty)
}
