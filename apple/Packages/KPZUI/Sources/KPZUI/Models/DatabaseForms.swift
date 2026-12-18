// The forms behind the database sheets (M5; UX.md, Settings): Database Settings, Change
// Master Key and New Database. Each holds what the user typed until it is applied as core
// commands (or a new file) and saved.

import Foundation
import KPZCore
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
        return await editor.save()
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
    public var keyFileURL: URL?
    public private(set) var strength: StrengthEstimate?

    public init() {}

    /// Both password fields agree.
    public var passwordsMatch: Bool { password == confirmation }

    /// A password, a key file or both, and the two fields agree.
    public var isComplete: Bool {
        passwordsMatch && (!password.isEmpty || keyFileURL != nil)
    }

    /// Shown under the fields when they disagree (only once something is in the second).
    public var showsMismatch: Bool { !confirmation.isEmpty && !passwordsMatch }

    /// Reads the key file (security-scoped when picked in a panel) and builds the
    /// credentials. An empty password with a key file means key file only.
    func credentials() async throws -> Credentials {
        let keyData: Data? =
            if let keyFileURL { try await readKeyFile(keyFileURL) } else { nil }
        return Credentials(
            password: password.isEmpty && keyData != nil ? nil : Data(password.utf8),
            keyFile: keyData)
    }

    /// Forgets what was typed.
    public func clear() {
        password = ""
        confirmation = ""
        keyFileURL = nil
    }

    private func updateStrength() {
        strength = password.isEmpty ? nil : estimateStrength(password: Data(password.utf8))
    }
}

/// Reads a key file the user picked, with its security scope opened around the read.
func readKeyFile(_ url: URL) async throws -> Data {
    try await offMain {
        let started = url.startAccessingSecurityScopedResource()
        defer { if started { url.stopAccessingSecurityScopedResource() } }
        return try Data(contentsOf: url)
    }
}

/// The Change Master Key sheet: new credentials, applied and saved.
@MainActor
@Observable
public final class ChangeMasterKeyModel {
    public let form = CredentialsForm()
    public private(set) var isApplying = false
    public private(set) var failed = false
    @ObservationIgnored private weak var editor: DatabaseEditor?

    public init(editor: DatabaseEditor?) {
        self.editor = editor
    }

    /// Sets the new credentials and saves. True when the file holds them. The form is
    /// cleared either way once the credentials were read.
    @discardableResult
    public func apply() async -> Bool {
        guard let editor, form.isComplete, !isApplying else { return false }
        isApplying = true
        failed = false
        defer { isApplying = false }
        do {
            let credentials = try await form.credentials()
            form.clear()
            try editor.apply(.changeCredentials(credentials: credentials))
        } catch {
            form.clear()
            failed = true
            return false
        }
        return await editor.save()
    }
}

/// The New Database sheet: a name and credentials.
@MainActor
@Observable
public final class NewDatabaseModel {
    public var name = ""
    public let form = CredentialsForm()
    public private(set) var isCreating = false
    public private(set) var failure: CreateFailure?

    /// Why a database could not be created. No paths (rule 4).
    public enum CreateFailure: Sendable, Equatable {
        case fileExists, keyFileUnreadable, writeFailed
    }

    public init() {}

    public var isComplete: Bool {
        !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && form.isComplete
    }

    /// Creates the file at `url` and opens it unlocked in `app`. Nil on failure
    /// (`failure` says why).
    public func create(at url: URL, in app: AppModel) async -> DatabaseSession? {
        guard isComplete, !isCreating else { return nil }
        isCreating = true
        failure = nil
        defer { isCreating = false }
        do {
            let session = try await app.createDatabase(
                at: url, name: name.trimmingCharacters(in: .whitespacesAndNewlines),
                password: form.password, keyFile: form.keyFileURL)
            form.clear()
            return session
        } catch AppModel.CreateError.fileExists {
            failure = .fileExists
        } catch AppModel.CreateError.keyFile {
            failure = .keyFileUnreadable
        } catch {
            failure = .writeFailed
        }
        return nil
    }
}
