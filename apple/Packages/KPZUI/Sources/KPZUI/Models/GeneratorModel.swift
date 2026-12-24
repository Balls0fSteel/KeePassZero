// The password generator (UX.md, Generator): characters or a passphrase, a strength
// estimate, copy, and "use" for the entry editor. Generation and the estimate run in the
// core (OS randomness, unbiased sampling).

import Foundation
import KPZCore
import Observation

/// One generator: its settings, the current candidate and its strength.
@MainActor
@Observable
public final class GeneratorModel {
    public enum Mode: String, CaseIterable, Identifiable, Sendable, Codable {
        case characters, passphrase
        public var id: String { rawValue }
    }

    public var mode: Mode = .characters { didSet { regenerate() } }

    // Characters
    public var length: Int = 20 { didSet { if length != oldValue { regenerate() } } }
    public var lower = true { didSet { regenerate() } }
    public var upper = true { didSet { regenerate() } }
    public var digits = true { didSet { regenerate() } }
    public var symbols = true { didSet { regenerate() } }
    public var excludeLookalikes = false { didSet { regenerate() } }
    public var exclude = "" { didSet { if exclude != oldValue { regenerate() } } }

    // Passphrase
    public var words: Int = 6 { didSet { if words != oldValue { regenerate() } } }
    public var separator = "-" { didSet { if separator != oldValue { regenerate() } } }
    public var capitalize = false { didSet { regenerate() } }
    public var addDigit = false { didSet { regenerate() } }

    /// The candidate as the core gave it (UTF-8).
    public private(set) var password = Data()
    /// The strength of the candidate.
    public private(set) var strength: StrengthEstimate?
    /// The generator's own entropy for these settings, in bits (what an attacker who knows
    /// the settings faces).
    public private(set) var entropyBits: Double = 0
    /// True when the settings allow no character at all.
    public private(set) var settingsInvalid = false

    public static let lengthRange = 4...128
    public static let wordRange = 3...20

    @ObservationIgnored private let services: SessionServices?
    // Keep an explicit list of settings. Never encode the model or the candidate.
    private struct Preferences: Codable {
        var mode: Mode = .characters
        var length = 20
        var lower = true
        var upper = true
        var digits = true
        var symbols = true
        var excludeLookalikes = false
        var exclude = ""
        var words = 6
        var separator = "-"
        var capitalize = false
        var addDigit = false
    }

    static let preferencesKey = "generator.profiles.v1"

    private static func preferences(in defaults: UserDefaults) -> Preferences {
        guard let data = defaults.data(forKey: preferencesKey),
            let settings = try? JSONDecoder().decode(Preferences.self, from: data)
        else { return Preferences() }
        return settings
    }

    /// A generator of its own, copying with the app's clipboard rules.
    public convenience init(app: AppModel) { self.init(services: app.services) }

    init(services: SessionServices?) {
        self.services = services
        if let services {
            let saved = Self.preferences(in: services.settings.storage)
            mode = saved.mode
            length = saved.length.clamped(to: Self.lengthRange)
            lower = saved.lower
            upper = saved.upper
            digits = saved.digits
            symbols = saved.symbols
            excludeLookalikes = saved.excludeLookalikes
            exclude = saved.exclude
            words = saved.words.clamped(to: Self.wordRange)
            separator = saved.separator
            capitalize = saved.capitalize
            addDigit = saved.addDigit
        }
        regenerate()
    }

    /// Remember only the settings actually used. Another open generator may
    /// have saved the other mode since this window opened.
    func rememberProfile() {
        guard let defaults = services?.settings.storage, !password.isEmpty else { return }
        var saved = Self.preferences(in: defaults)
        saved.mode = mode
        switch mode {
        case .characters:
            saved.length = length
            saved.lower = lower
            saved.upper = upper
            saved.digits = digits
            saved.symbols = symbols
            saved.excludeLookalikes = excludeLookalikes
            saved.exclude = exclude
        case .passphrase:
            saved.words = words
            saved.separator = separator
            saved.capitalize = capitalize
            saved.addDigit = addDigit
        }
        if let data = try? JSONEncoder().encode(saved) {
            defaults.set(data, forKey: Self.preferencesKey)
        }
    }

    /// A generator with no clipboard (previews, tests).
    public convenience init() { self.init(services: nil) }

    /// The candidate as text, for display.
    public var passwordText: String { String(decoding: password, as: UTF8.self) }

    public var profile: PasswordProfile {
        switch mode {
        case .characters:
            .charset(profile: CharsetProfile(
                length: UInt32(clamping: length.clamped(to: Self.lengthRange)),
                lower: lower, upper: upper, digits: digits, symbols: symbols,
                include: "", exclude: exclude, excludeLookalikes: excludeLookalikes,
                eachClass: true))
        case .passphrase:
            .passphrase(profile: PassphraseProfile(
                words: UInt32(clamping: words.clamped(to: Self.wordRange)),
                separator: separator, capitalize: capitalize, addDigit: addDigit))
        }
    }

    /// Draws a new candidate.
    public func regenerate() {
        let profile = profile
        do {
            password = try generatePassword(profile: profile)
            settingsInvalid = false
            entropyBits = profileEntropy(profile: profile)
            strength = estimateStrength(password: password)
        } catch {
            password = Data()
            strength = nil
            entropyBits = 0
            settingsInvalid = true
        }
    }

    /// Copies the candidate with the clipboard rules.
    public func copy() {
        guard let services, !password.isEmpty else { return }
        rememberProfile()
        services.clipboard.copy(secret: password, clearAfter: services.settings.clipboardClearAfter)
    }
}

extension Comparable {
    func clamped(to range: ClosedRange<Self>) -> Self {
        min(max(self, range.lowerBound), range.upperBound)
    }
}
