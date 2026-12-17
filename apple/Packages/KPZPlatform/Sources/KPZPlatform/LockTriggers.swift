// Auto-lock triggers (D12): system sleep, screen lock, user switch, idle time, quit.
// The app listens to `reasons` and locks the databases.

import Foundation

/// Why the databases should lock now.
public enum LockReason: Sendable, Equatable, Hashable {
    /// The Mac is going to sleep.
    case sleep
    /// The screen locked or the screen saver started.
    case screenLocked
    /// Another user took over the session (fast user switching).
    case sessionResigned
    /// No user input for the idle time in AppSettings.
    case idle
    /// The app is quitting.
    case quit
}

/// Watches the system and emits a `LockReason` when the databases should lock.
@MainActor
public final class LockTriggers {
    /// The reasons, as they happen. One consumer.
    public let reasons: AsyncStream<LockReason>
    private let continuation: AsyncStream<LockReason>.Continuation

    /// Minutes without input before `.idle`; 0 or less turns the idle lock off.
    public var idleMinutes: Int

    public init(idleMinutes: Int = 10) {
        self.idleMinutes = idleMinutes
        (reasons, continuation) = AsyncStream.makeStream(of: LockReason.self)
    }

    /// Starts watching: NSWorkspace willSleep and sessionDidResignActive, the
    /// distributed "com.apple.screenIsLocked" notification, an idle timer.
    public func start() {
        // TODO(wave1): observers per the settings (lockOnSleep, lockOnScreenLock, ...).
    }

    /// Stops watching. `reasons` stays open.
    public func stop() {
        // TODO(wave1): remove observers, cancel the idle timer.
    }

    /// Emits `reason` now (the app's quit handler, and tests).
    public func fire(_ reason: LockReason) {
        continuation.yield(reason)
    }
}
