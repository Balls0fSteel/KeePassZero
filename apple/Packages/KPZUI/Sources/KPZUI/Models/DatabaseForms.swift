// The forms behind the database sheets (M5; UX.md, Settings): Database Settings, Change
// Master Key and New Database. Each holds what the user typed until it is applied as core
// commands (or a new file) and saved.

import Foundation
import KPZCore
import KPZPlatform
import Observation

// MARK: - Database settings

/// The key derivation choices the settings sheet offers.
public enum KdfChoice: String, CaseIterable, Identifiable, Sendable {
    case argon2id, argon2d, aesKdf
    public var id: String { rawValue }
}

/// The Database Settings sheet: name, description, default user name, recycle bin, history
/// limits, key derivation and cipher.
@MainActor
@Observable
public final class DatabaseSettingsModel {
    public var name: String
    public var descriptionText: String
    public var defaultUserName: String
    public var recycleBinEnabled: Bool
    public var limitHistoryItems: Bool
    public var historyMaxItems: Int
    public var limitHistorySize: Bool
    /// MiB per entry.
    public var historyMaxSizeMiB: Int
    public var kdf: KdfChoice
    public var argonMemoryMiB: Int
    public var argonIterations: Int
    public var argonParallelism: Int
    public var aesRounds: Int
    public var cipher: CipherKind
    /// True while the change is applied and saved.
    public private(set) var isApplying = false
    /// The settings could not be applied (the core refused); no details (rule 4).
    public private(set) var failed = false

    public static let memoryRange = 1...4096
    public static let iterationRange = 1...100
    public static let parallelismRange = 1...64
    public static let aesRoundsRange = 1...1_000_000_000
    public static let historyItemsRange = 0...1000
    public static let historySizeRange = 1...1024

    @ObservationIgnored private let original: DatabaseSettings
    /// What the form showed at the start, as the core would take it: a value the form
    /// rounds (history size in MiB, a KDF cost below the form's range) is not a change
    /// until the user edits it.
    @ObservationIgnored private var initialSettings: DatabaseSettings?
    @ObservationIgnored private var initialKdf: KdfSettings?
    @ObservationIgnored private let originalCipher: CipherKind
    @ObservationIgnored private var initialItems = 0
    @ObservationIgnored private var initialSizeMiB = 0
    @ObservationIgnored private weak var editor: DatabaseEditor?

    /// The settings of `editor`'s database.
    public convenience init(editor: DatabaseEditor) throws {
        let settings = try editor.vault.databaseSettings()
        let info = try editor.vault.info()
        self.init(settings: settings, kdf: info.kdf, cipher: info.cipher)
        self.editor = editor
    }

    /// A form over fixed values (previews, snapshots); `apply` does nothing.
    public init(settings: DatabaseSettings, kdf: KdfSettings, cipher: CipherKind) {
        original = settings
        originalCipher = cipher
        name = settings.name
        descriptionText = settings.description
        defaultUserName = settings.defaultUserName
        recycleBinEnabled = settings.recycleBinEnabled
        limitHistoryItems = settings.historyMaxItems >= 0
        historyMaxItems = settings.historyMaxItems >= 0 ? Int(settings.historyMaxItems) : 10
        limitHistorySize = settings.historyMaxSize >= 0
        historyMaxSizeMiB =
            settings.historyMaxSize >= 0
            ? max(1, Int((settings.historyMaxSize + (1 << 20) - 1) >> 20)) : 6
        self.cipher = cipher
        // Sensible starting values for a family the file does not use yet.
        argonMemoryMiB = 64
        argonIterations = 2
        argonParallelism = 2
        aesRounds = 2_000_000
        switch kdf {
        case .argon2id(let memory, let iterations, let parallelism):
            self.kdf = .argon2id
            argonMemoryMiB = Int(clamping: memory >> 20)
            argonIterations = Int(clamping: iterations)
            argonParallelism = Int(parallelism)
        case .argon2d(let memory, let iterations, let parallelism):
            self.kdf = .argon2d
            argonMemoryMiB = Int(clamping: memory >> 20)
            argonIterations = Int(clamping: iterations)
            argonParallelism = Int(parallelism)
        case .aesKdf(let rounds):
            self.kdf = .aesKdf
            aesRounds = Int(clamping: rounds)
        }
        initialItems = historyMaxItems
        initialSizeMiB = historyMaxSizeMiB
        initialSettings = databaseSettings
        initialKdf = kdfSettings
    }

    /// The settings as the core takes them.
    public var databaseSettings: DatabaseSettings {
        DatabaseSettings(
            name: name.trimmingCharacters(in: .whitespacesAndNewlines),
            description: descriptionText, defaultUserName: defaultUserName,
            recycleBinEnabled: recycleBinEnabled,
            historyMaxItems: historyItemsValue, historyMaxSize: historySizeValue,
            color: original.color)
    }

    /// The history limits; an untouched value stays exactly as the file has it (the form
    /// shows sizes in whole MiB).
    private var historyItemsValue: Int32 {
        guard limitHistoryItems else { return -1 }
        if original.historyMaxItems >= 0, historyMaxItems == initialItems {
            return original.historyMaxItems
        }
        return Int32(historyMaxItems.clamped(to: Self.historyItemsRange))
    }

    private var historySizeValue: Int64 {
        guard limitHistorySize else { return -1 }
        if original.historyMaxSize >= 0, historyMaxSizeMiB == initialSizeMiB {
            return original.historyMaxSize
        }
        return Int64(historyMaxSizeMiB.clamped(to: Self.historySizeRange)) << 20
    }

    /// The key derivation as the core takes it.
    public var kdfSettings: KdfSettings {
        let memory = UInt64(argonMemoryMiB.clamped(to: Self.memoryRange)) << 20
        let iterations = UInt64(argonIterations.clamped(to: Self.iterationRange))
        let lanes = UInt32(argonParallelism.clamped(to: Self.parallelismRange))
        switch kdf {
        case .argon2id: return .argon2id(memory: memory, iterations: iterations, parallelism: lanes)
        case .argon2d: return .argon2d(memory: memory, iterations: iterations, parallelism: lanes)
        case .aesKdf: return .aesKdf(rounds: UInt64(aesRounds.clamped(to: Self.aesRoundsRange)))
        }
    }

    /// What is below the floor in the key derivation as the form stands (D27); nil when it
    /// reaches it. A warning only: the settings are never refused.
    public var kdfWeakness: KdfWeakness? { kdfSettingsWeakness(settings: kdfSettings) }

    /// Saving asks first: the user just chose weak key derivation settings. A database that
    /// already had weak settings and keeps them is not asked again (the warning still shows).
    public var needsWeakKdfConfirmation: Bool {
        kdfWeakness != nil && kdfSettings != initialKdf
    }

    /// Something differs from the database.
    public var hasChanges: Bool {
        databaseSettings != initialSettings || kdfSettings != initialKdf || cipher != originalCipher
    }

    /// Applies what changed as commands, then saves. True when the file holds it.
    @discardableResult
    public func apply() async -> Bool {
        guard let editor, !isApplying else { return false }
        isApplying = true
        failed = false
        defer { isApplying = false }
        do {
            if databaseSettings != initialSettings {
                try editor.apply(.setDatabaseSettings(settings: databaseSettings))
            }
            if kdfSettings != initialKdf { try editor.apply(.setKdf(kdf: kdfSettings)) }
            if cipher != originalCipher { try editor.apply(.setCipher(cipher: cipher)) }
        } catch {
            failed = true
            return false
        }
        return await write(editor)
    }

    /// The changes are made, but the file does not hold them: why. Only a new try or closing
    /// makes sense then.
    public private(set) var notSaved: SaveFailure?
    /// Saving needs the newer file format, which the user has not agreed to yet.
    public var needsUpgrade: Bool { editor.map { !$0.allowUpgrade } ?? false }
    public func allowUpgrade() { editor?.allowUpgrade = true }

    /// Saves again after `notSaved`.
    public func retry() async -> Bool {
        guard let editor, notSaved != nil, !isApplying else { return false }
        isApplying = true
        defer { isApplying = false }
        return await write(editor)
    }

    private func write(_ editor: DatabaseEditor) async -> Bool {
        let saved = await editor.save()
        notSaved = saved ? nil : editor.lastFailure ?? .writeFailed
        return saved
    }
}

// MARK: - Credentials

/// A new password (typed twice) and an optional key file: Change Master Key and New
/// Database. The password is cleared once used.
@MainActor
@Observable
public final class CredentialsForm {
    public var password = "" { didSet { if password != oldValue { updateStrength() } } }
    public var confirmation = ""
    public var keyFileURL: URL? { didSet { if keyFileURL != newKeyFileURL { newKeyFileURL = nil } } }
    /// The chosen key file was made here just now: the form says how much depends on it.
    public private(set) var newKeyFileURL: URL?
    public private(set) var strength: StrengthEstimate?

    public init() {}

    /// Both password fields agree.
    public var passwordsMatch: Bool { password == confirmation }

    /// A password, a key file or both, and the two fields agree.
    public var isComplete: Bool { isComplete(allowingEmpty: false) }

    /// With `allowingEmpty` (a hardware key is chosen) nothing typed is fine too: the key
    /// alone protects the database.
    public func isComplete(allowingEmpty: Bool) -> Bool {
        passwordsMatch && (allowingEmpty || !password.isEmpty || keyFileURL != nil)
    }

    /// No password and no key file chosen.
    public var isEmpty: Bool { password.isEmpty && keyFileURL == nil }

    /// Shown under the fields when they disagree (only once something is in the second).
    public var showsMismatch: Bool { !confirmation.isEmpty && !passwordsMatch }

    /// Reads the key file (security-scoped when picked in a panel) and builds the
    /// credentials. An empty password with a key file means key file only.
    func credentials(forHardwareKey: Bool = false) async throws -> Credentials {
        let keyData: Data? =
            if let keyFileURL { try await readKeyFile(keyFileURL) } else { nil }
        return Credentials(
            password: password.isEmpty && (keyData != nil || forHardwareKey)
                ? nil : Data(password.utf8),
            keyFile: keyData)
    }

    /// Why a new key file is not used.
    public enum KeyFileFailure: Sendable, Equatable {
        case exists, notSaved
    }

    /// Writes a new random key file at `url`, where nothing may be yet, and uses it once it
    /// was read back. Nil when that worked.
    func createKeyFile(at url: URL) async -> KeyFileFailure? {
        let started = url.startAccessingSecurityScopedResource()
        defer { if started { url.stopAccessingSecurityScopedResource() } }
        guard let key = try? newKeyFile() else { return .notSaved }
        do {
            try await offMain { try PrivateFile.create(key, at: url) }
        } catch CocoaError.fileWriteFileExists {
            return .exists
        } catch {
            return .notSaved
        }
        return await useNewKeyFile(url, holding: key)
    }

    /// Uses the key file just saved at `url` if it holds exactly `key`.
    func useNewKeyFile(_ url: URL, holding key: Data) async -> KeyFileFailure? {
        guard let read = try? await readKeyFile(url), read == key else { return .notSaved }
        newKeyFileURL = url
        keyFileURL = url
        return nil
    }

    /// Forgets what was typed.
    public func clear() {
        clearPasswords()
        keyFileURL = nil
    }

    /// Forgets the passwords; a chosen or new key file stays.
    func clearPasswords() {
        password = ""
        confirmation = ""
    }

    private func updateStrength() {
        strength = password.isEmpty ? nil : estimateStrength(password: Data(password.utf8))
    }
}

/// Reads a key file the user picked, with its security scope opened around the read.
func readKeyFile(_ url: URL) async throws -> Data {
    let started = url.startAccessingSecurityScopedResource()
    defer { if started { url.stopAccessingSecurityScopedResource() } }
    return try await FileReader().read(url).data
}

/// What is asked before a master key with less than the user may expect is used.
public enum MasterKeyQuestion: Sendable, Equatable {
    /// Nothing but the hardware key.
    case hardwareKeyAlone
    /// A key file and no password; with a hardware key too, or not.
    case noPassword(hardwareKey: Bool)
    /// The key file in use is not part of the new master key.
    case stopKeyFile(hardwareKey: Bool)
    /// No key file is chosen, and the app cannot tell whether one is in use.
    case unknownKeyFile(hardwareKey: Bool)

    @MainActor
    static func about(_ form: CredentialsForm, hardwareKey: Bool, inUse: KeyFileInUse = .none) -> Self? {
        if hardwareKey, form.isEmpty { return .hardwareKeyAlone }
        if form.keyFileURL != nil { return form.password.isEmpty ? .noPassword(hardwareKey: hardwareKey) : nil }
        switch inUse {
        case .none: return nil
        case .file: return .stopKeyFile(hardwareKey: hardwareKey)
        case .unknown: return .unknownKeyFile(hardwareKey: hardwareKey)
        }
    }
}

/// The Change Master Key sheet: new credentials and hardware key, applied and saved.
///
/// The hardware key choice: a database without one can add one (the control is off by
/// default); one with a key keeps it (the control starts on, "use another key" off), may
/// replace it, or remove it by turning the control off. The key is asked once while the
/// change is made (a touch may be needed), and again by the save that follows.
@MainActor
@Observable
public final class ChangeMasterKeyModel {
    public let form = CredentialsForm()
    /// "Protect with a hardware key": the new key, if any.
    public let hardwareKey: HardwareKeyChoice
    /// The database is protected by a hardware key now.
    public let hadHardwareKey: Bool
    /// With a key now and the control on: choose another key or slot instead of keeping it.
    public var replaceKey = false {
        didSet { if replaceKey { hardwareKey.resume() } else { hardwareKey.release() } }
    }
    public private(set) var isApplying = false
    public private(set) var failed = false
    /// The key file could not be read, when that was the reason.
    public private(set) var keyFileUnreadable = false
    /// Why the hardware key did not work, when that was the reason.
    public private(set) var keyProblem: HardwareKeyProblem?
    /// The new key is being asked (touch it).
    public private(set) var isWaitingForKey = false
    @ObservationIgnored private weak var editor: DatabaseEditor?
    @ObservationIgnored private var pendingDevice: HardwareKeyDevice?

    public init(editor: DatabaseEditor?) {
        self.editor = editor
        hadHardwareKey = editor?.usesHardwareKey ?? false
        // Who only wants another password keeps the key file.
        if case .file(let url) = editor?.keyFileInUse { form.keyFileURL = url }
        hardwareKey = HardwareKeyChoice(service: editor?.sessionServices.hardwareKeys)
        if hadHardwareKey {
            hardwareKey.slot = editor?.hardwareKeyDevice?.slot ?? 2
            hardwareKey.isOn = true
            hardwareKey.release()  // listing starts only when "use another key" is chosen
        }
    }

    /// What to ask before `apply`; nil when nothing.
    public var question: MasterKeyQuestion? {
        .about(form, hardwareKey: hardwareKey.isOn, inUse: editor?.keyFileInUse ?? .none)
    }

    /// The user turned the key off but typed nothing: the database would have no key at all.
    public var removalLeavesNothing: Bool { hadHardwareKey && !hardwareKey.isOn && form.isEmpty }

    /// Enough is entered to apply.
    public var isComplete: Bool {
        form.isComplete(allowingEmpty: hardwareKey.isOn) && !removalLeavesNothing
    }

    /// The touch prompt shows: the new key, or the current one kept.
    public var showsTouchPrompt: Bool { isWaitingForKey || (editor?.isAskingKey ?? false) }

    /// Ends the wait for a touch.
    public func cancelKeyWait() {
        (pendingDevice ?? editor?.hardwareKeyDevice)?.cancel()
    }

    /// The sheet closed: stop listing keys and forget the form.
    public func close() {
        form.clear()
        hardwareKey.release()
    }

    /// Sets the new credentials and saves. True when the file holds them. The passwords are
    /// cleared either way; the key file stays chosen when the change failed, so that another
    /// try does not go on without it.
    @discardableResult
    public func apply() async -> Bool {
        guard let editor, isComplete, !isApplying else { return false }
        isApplying = true
        failed = false
        keyFileUnreadable = false
        keyProblem = nil
        defer {
            isApplying = false
            isWaitingForKey = false
        }
        let device: HardwareKeyDevice? =
            if !hardwareKey.isOn {
                nil
            } else if hadHardwareKey, !replaceKey {
                editor.hardwareKeyDevice
            } else {
                hardwareKey.makeDevice()
            }
        let isNewDevice = device != nil && device !== editor.hardwareKeyDevice
        pendingDevice = isNewDevice ? device : nil
        if isNewDevice { device?.onAsking { [weak self] asking in self?.isWaitingForKey = asking } }
        defer {
            if isNewDevice, pendingDevice != nil { device?.onAsking(nil) }
            pendingDevice = nil
        }
        do {
            let credentials: Credentials
            do {
                credentials = try await form.credentials(forHardwareKey: device != nil)
            } catch {
                keyFileUnreadable = true
                throw error
            }
            let keyFile = form.keyFileURL
            form.clearPasswords()
            if hadHardwareKey || device != nil {
                try await editor.changeKey(credentials: credentials, device: device, keyFile: keyFile)
            } else {
                try editor.changeKey(credentials, keyFile: keyFile)
            }
            form.clear()
        } catch {
            form.clearPasswords()
            failed = true
            if let problem = HardwareKeyProblem.from(
                error, accessDenied: device?.accessDenied ?? false)
            {
                keyProblem = problem
            } else if case VaultError.Cancelled = error {
                keyProblem = .cancelled
            }
            return false
        }
        return await write(editor)
    }

    /// The new key is set, but the file still opens with the old one: why it was not saved.
    /// Only a new try or closing makes sense then.
    public private(set) var notSaved: SaveFailure?
    /// Saving needs the newer file format, which the user has not agreed to yet.
    public var needsUpgrade: Bool { editor.map { !$0.allowUpgrade } ?? false }
    public func allowUpgrade() { editor?.allowUpgrade = true }

    /// Saves again after `notSaved`.
    public func retry() async -> Bool {
        guard let editor, notSaved != nil, !isApplying else { return false }
        isApplying = true
        defer { isApplying = false }
        return await write(editor)
    }

    private func write(_ editor: DatabaseEditor) async -> Bool {
        let saved = await editor.save()
        notSaved = saved ? nil : editor.lastFailure ?? .writeFailed
        return saved
    }
}

/// The New Database sheet: a name, credentials and, optionally, a hardware key.
@MainActor
@Observable
public final class NewDatabaseModel {
    public var name = ""
    public let form = CredentialsForm()
    /// "Use a hardware key": off by default. With it on, nothing typed is fine: the key
    /// alone then protects the database (and losing it loses the database).
    public let hardwareKey: HardwareKeyChoice
    public private(set) var isCreating = false
    public private(set) var failure: CreateFailure?
    /// The new key is being asked (touch it).
    public private(set) var isWaitingForKey = false
    /// The session being unlocked after the file was written (it asks the key again).
    public private(set) var unlocking: DatabaseSession?
    @ObservationIgnored private var pendingDevice: HardwareKeyDevice?
    /// Key derivation for the new file; nil takes the core's default (tests pass a cheap one).
    @ObservationIgnored var kdf: KdfSettings?

    /// Why a database could not be created. No paths (rule 4).
    public enum CreateFailure: Sendable, Equatable {
        case fileExists, keyFileUnreadable, writeFailed
        case hardwareKey(HardwareKeyProblem)
    }

    public init(hardwareKeys: HardwareKeyService? = nil) {
        hardwareKey = HardwareKeyChoice(service: hardwareKeys)
    }

    public var isComplete: Bool {
        !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && form.isComplete(allowingEmpty: hardwareKey.isOn)
    }

    /// What to ask before creating; nil when nothing.
    public var question: MasterKeyQuestion? { .about(form, hardwareKey: hardwareKey.isOn) }

    /// The touch prompt shows: while the file is written, or while the new tab unlocks.
    public var showsTouchPrompt: Bool { isWaitingForKey || (unlocking?.unlockForm.isWaitingForKey ?? false) }

    /// Ends the wait for a touch.
    public func cancelKeyWait() {
        if let unlocking, unlocking.unlockForm.isWaitingForKey {
            unlocking.cancelUnlock()
        } else {
            pendingDevice?.cancel()
        }
    }

    /// The sheet closed: stop listing keys and forget the form.
    public func close() {
        form.clear()
        hardwareKey.release()
    }

    /// Creates the file at `url` and opens it unlocked in `app`. Nil on failure
    /// (`failure` says why).
    public func create(at url: URL, in app: AppModel) async -> DatabaseSession? {
        guard isComplete, !isCreating else { return nil }
        isCreating = true
        failure = nil
        unlocking = nil
        defer {
            isCreating = false
            isWaitingForKey = false
            unlocking = nil
            pendingDevice = nil
        }
        let device = hardwareKey.makeDevice()
        pendingDevice = device
        device?.onAsking { [weak self] asking in self?.isWaitingForKey = asking }
        defer { device?.onAsking(nil) }
        do {
            let session = try await app.createDatabase(
                at: url, name: name.trimmingCharacters(in: .whitespacesAndNewlines),
                password: form.password, keyFile: form.keyFileURL, kdf: kdf,
                hardwareKey: device.map {
                    NewDatabaseKey(device: $0, slot: hardwareKey.slot, keyID: hardwareKey.selectedKeyID)
                },
                willUnlock: { [weak self] in self?.unlocking = $0 })
            form.clear()
            return session
        } catch {
            failure = Self.failure(for: error, device: device)
        }
        return nil
    }

    /// Writes the file at `url` without opening it; the form keeps what was typed, as the
    /// user may still cancel choosing a place. False on failure (`failure` says why).
    public func write(to url: URL, in app: AppModel) async -> Bool {
        guard isComplete, !isCreating else { return false }
        isCreating = true
        failure = nil
        defer { isCreating = false }
        do {
            try await app.writeDatabase(
                at: url, name: name.trimmingCharacters(in: .whitespacesAndNewlines),
                password: form.password, keyFile: form.keyFileURL, kdf: kdf)
            return true
        } catch {
            failure = Self.failure(for: error, device: nil)
            return false
        }
    }

    private static func failure(for error: any Error, device: HardwareKeyDevice?) -> CreateFailure {
        switch error {
        case AppModel.CreateError.fileExists: return .fileExists
        case AppModel.CreateError.keyFile: return .keyFileUnreadable
        case VaultError.Cancelled where device != nil: return .hardwareKey(.cancelled)
        default:
            if let problem = HardwareKeyProblem.from(
                error, accessDenied: device?.accessDenied ?? false)
            {
                return .hardwareKey(problem)
            }
            return .writeFailed
        }
    }
}

/// The hardware key a new database is made with (M7).
struct NewDatabaseKey {
    let device: HardwareKeyDevice
    let slot: Int
    let keyID: UInt64?
}

extension KdfWeakness {
    /// The inline warning under the key derivation settings (D27).
    public var warning: String {
        switch self {
        case .lowMemory:
            String(localized: "Less than 32 MiB of memory makes guessing the password much cheaper for an attacker. Use 64 MiB or more.", bundle: .module)
        case .fewIterations:
            String(localized: "Fewer than 2 iterations makes guessing the password cheaper for an attacker. Use 2 or more.", bundle: .module)
        case .fewRounds:
            String(localized: "Fewer than 100,000 rounds makes guessing the password much cheaper for an attacker. Use millions.", bundle: .module)
        }
    }
}
