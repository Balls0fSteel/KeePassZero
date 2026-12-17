// App-wide settings over UserDefaults (UX.md, Settings; defaults from docs/work/m4-mac-read.md).

import Foundation
import Observation

/// The user's settings. Each property is stored in UserDefaults when it changes.
@MainActor
@Observable
public final class AppSettings {
    /// UserDefaults keys.
    public enum Key: String, CaseIterable, Sendable {
        case idleLockMinutes, lockOnSleep, lockOnScreenLock, lockOnUserSwitch
        case clipboardSeconds, recentListEnabled, quickUnlockDays, searchProtected
        case blockScreenCapture
    }

    /// Lock after this many minutes without input; 0 turns the idle lock off.
    public var idleLockMinutes: Int { didSet { save(.idleLockMinutes, idleLockMinutes) } }
    /// Lock when the Mac sleeps.
    public var lockOnSleep: Bool { didSet { save(.lockOnSleep, lockOnSleep) } }
    /// Lock when the screen locks or the screen saver starts.
    public var lockOnScreenLock: Bool { didSet { save(.lockOnScreenLock, lockOnScreenLock) } }
    /// Lock when another user takes over the session.
    public var lockOnUserSwitch: Bool { didSet { save(.lockOnUserSwitch, lockOnUserSwitch) } }
    /// Clear copied secrets after this many seconds; 0 never clears.
    public var clipboardSeconds: Int { didSet { save(.clipboardSeconds, clipboardSeconds) } }
    /// Keep the recent-databases list.
    public var recentListEnabled: Bool { didSet { save(.recentListEnabled, recentListEnabled) } }
    /// Quick unlock expires this many days after the last full unlock.
    public var quickUnlockDays: Int { didSet { save(.quickUnlockDays, quickUnlockDays) } }
    /// Search protected field values too.
    public var searchProtected: Bool { didSet { save(.searchProtected, searchProtected) } }
    /// Keep windows out of screenshots and screen sharing.
    public var blockScreenCapture: Bool {
        didSet { save(.blockScreenCapture, blockScreenCapture) }
    }

    @ObservationIgnored private let defaults: UserDefaults

    /// Reads the settings from `defaults`; missing keys take the defaults.
    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        func int(_ key: Key, _ fallback: Int) -> Int {
            defaults.object(forKey: key.rawValue) as? Int ?? fallback
        }
        func bool(_ key: Key, _ fallback: Bool) -> Bool {
            defaults.object(forKey: key.rawValue) as? Bool ?? fallback
        }
        idleLockMinutes = int(.idleLockMinutes, 10)
        lockOnSleep = bool(.lockOnSleep, true)
        lockOnScreenLock = bool(.lockOnScreenLock, true)
        lockOnUserSwitch = bool(.lockOnUserSwitch, true)
        clipboardSeconds = int(.clipboardSeconds, 30)
        recentListEnabled = bool(.recentListEnabled, true)
        quickUnlockDays = int(.quickUnlockDays, 7)
        searchProtected = bool(.searchProtected, false)
        blockScreenCapture = bool(.blockScreenCapture, false)
    }

    /// The clipboard delay as a Duration, or nil when clearing is off.
    public var clipboardClearAfter: Duration? {
        clipboardSeconds > 0 ? .seconds(clipboardSeconds) : nil
    }

    private func save(_ key: Key, _ value: some Any) {
        defaults.set(value, forKey: key.rawValue)
    }
}
