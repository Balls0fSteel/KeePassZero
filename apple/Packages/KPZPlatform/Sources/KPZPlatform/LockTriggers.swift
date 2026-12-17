// Auto-lock triggers (D12): system sleep, screen lock, user switch, idle time, quit.
// The app listens to `reasons` and locks the databases.

import Foundation

#if os(macOS)
    import AppKit
    import CoreGraphics
#endif

/// Why the databases should lock now.
public enum LockReason: Sendable, Equatable, Hashable {
    /// The Mac is going to sleep.
    case sleep
    /// The screen locked, the screen saver started or the displays went to sleep.
    case screenLocked
    /// Another user took over the session (fast user switching).
    case sessionResigned
    /// No user input for the idle time in AppSettings.
    case idle
    /// The app is quitting.
    case quit
}

/// Watches the system and emits a `LockReason` when the databases should lock.
///
/// Every reason arrives on the main actor through `reasons`. With `settings`, each trigger
/// follows its switch there at the moment it fires (`lockOnSleep`, `lockOnScreenLock`,
/// `lockOnUserSwitch`, `idleLockMinutes`); quitting always locks.
@MainActor
public final class LockTriggers {
    /// Where the system notifications come from. Tests pass their own centers.
    public struct Centers {
        /// NSWorkspace's center: will-sleep, screens-did-sleep, session-did-resign-active.
        public var workspace: NotificationCenter
        /// The distributed center: "com.apple.screenIsLocked" and the screen saver start.
        public var distributed: NotificationCenter
        /// The app's center: will-terminate.
        public var app: NotificationCenter

        public init(
            workspace: NotificationCenter, distributed: NotificationCenter,
            app: NotificationCenter
        ) {
            self.workspace = workspace
            self.distributed = distributed
            self.app = app
        }

        #if os(macOS)
            /// The real centers.
            public static var system: Centers {
                Centers(
                    workspace: NSWorkspace.shared.notificationCenter,
                    distributed: DistributedNotificationCenter.default(),
                    app: NotificationCenter.default)
            }
        #endif
    }

    /// Distributed notification posted when the screen locks.
    public static let screenIsLocked = Notification.Name("com.apple.screenIsLocked")
    /// Distributed notification posted when the screen saver starts.
    public static let screenSaverDidStart = Notification.Name("com.apple.screensaver.didstart")

    /// The reasons, as they happen. One consumer.
    public let reasons: AsyncStream<LockReason>
    private let continuation: AsyncStream<LockReason>.Continuation

    /// Minutes without input before `.idle` when there are no `settings`; 0 or less turns
    /// the idle lock off.
    public var idleMinutes: Int

    /// When set, the switches for each trigger are read from here.
    public let settings: AppSettings?
    /// How often the idle time is checked while started.
    public let pollInterval: Duration

    private let centers: Centers?
    private let idleSeconds: @MainActor () -> TimeInterval
    private var observers: [(NotificationCenter, any NSObjectProtocol)] = []
    private var idleTask: Task<Void, Never>?
    /// True after `.idle` fired, until input resumes: one `.idle` per idle stretch.
    private var idleFired = false

    /// - Parameters:
    ///   - idleMinutes: the idle limit when `settings` is nil.
    ///   - settings: the user's switches; nil means every trigger is on.
    ///   - centers: notification sources; nil on macOS means the system's.
    ///   - idleSeconds: seconds since the last user input; the default asks the window
    ///     server for any input event in this login session.
    ///   - pollInterval: how often the idle time is checked (15 s; never poll faster in the
    ///     app, the check wakes the process).
    public init(
        idleMinutes: Int = 10, settings: AppSettings? = nil, centers: Centers? = nil,
        idleSeconds: (@MainActor () -> TimeInterval)? = nil,
        pollInterval: Duration = .seconds(15)
    ) {
        self.idleMinutes = idleMinutes
        self.settings = settings
        self.pollInterval = pollInterval
        #if os(macOS)
            self.centers = centers ?? .system
        #else
            self.centers = centers
        #endif
        self.idleSeconds = idleSeconds ?? { LockTriggers.systemIdleSeconds() }
        (reasons, continuation) = AsyncStream.makeStream(of: LockReason.self)
    }

    isolated deinit {
        stop()
        continuation.finish()
    }

    /// True while `start()` is in effect.
    public var isRunning: Bool { !observers.isEmpty || idleTask != nil }

    /// Starts watching: NSWorkspace will-sleep, screens-did-sleep and
    /// session-did-resign-active, the distributed screen-locked and screen-saver
    /// notifications, the app's will-terminate, and an idle timer. Calling it again while
    /// running does nothing.
    public func start() {
        guard !isRunning else { return }
        idleFired = false
        #if os(macOS)
            if let centers {
                observe(centers.workspace, NSWorkspace.willSleepNotification, .sleep)
                observe(centers.workspace, NSWorkspace.screensDidSleepNotification, .screenLocked)
                observe(
                    centers.workspace, NSWorkspace.sessionDidResignActiveNotification,
                    .sessionResigned)
                observe(centers.distributed, Self.screenIsLocked, .screenLocked)
                observe(centers.distributed, Self.screenSaverDidStart, .screenLocked)
                observe(centers.app, NSApplication.willTerminateNotification, .quit)
            }
        #endif
        let interval = pollInterval
        idleTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: interval, tolerance: .seconds(5))
                guard !Task.isCancelled, let self else { return }
                self.checkIdle()
            }
        }
    }

    /// Stops watching. `reasons` stays open.
    public func stop() {
        for (center, token) in observers {
            center.removeObserver(token)
        }
        observers.removeAll()
        idleTask?.cancel()
        idleTask = nil
    }

    /// Emits `reason` now, whatever the settings say (the app's own lock command, tests).
    public func fire(_ reason: LockReason) {
        continuation.yield(reason)
    }

    /// Whether the trigger for `reason` is switched on now.
    public func isEnabled(_ reason: LockReason) -> Bool {
        switch reason {
        case .sleep: settings?.lockOnSleep ?? true
        case .screenLocked: settings?.lockOnScreenLock ?? true
        case .sessionResigned: settings?.lockOnUserSwitch ?? true
        case .idle: effectiveIdleMinutes > 0
        case .quit: true
        }
    }

    /// Checks the idle time once and emits `.idle` when the limit is reached. The timer
    /// calls this; tests call it directly. Emits once per idle stretch: input must resume
    /// before the next `.idle`.
    public func checkIdle() {
        let minutes = effectiveIdleMinutes
        guard minutes > 0 else {
            idleFired = false
            return
        }
        if idleSeconds() >= TimeInterval(minutes) * 60 {
            if !idleFired {
                idleFired = true
                continuation.yield(.idle)
            }
        } else {
            idleFired = false
        }
    }

    /// Seconds since the last keyboard, mouse or other input event in this login session.
    public nonisolated static func systemIdleSeconds() -> TimeInterval {
        #if os(macOS)
            // kCGAnyInputEventType (~0). `.null` would measure the time since a null event,
            // which is not user input and reads as days.
            guard let anyInput = CGEventType(rawValue: ~0) else { return 0 }
            return CGEventSource.secondsSinceLastEventType(
                .combinedSessionState, eventType: anyInput)
        #else
            return 0
        #endif
    }

    // MARK: - Private

    private var effectiveIdleMinutes: Int {
        settings?.idleLockMinutes ?? idleMinutes
    }

    private func trigger(_ reason: LockReason) {
        guard isEnabled(reason) else { return }
        continuation.yield(reason)
    }

    private func observe(
        _ center: NotificationCenter, _ name: Notification.Name, _ reason: LockReason
    ) {
        let token = center.addObserver(forName: name, object: nil, queue: nil) {
            [weak self] _ in
            Self.onMain { self?.trigger(reason) }
        }
        observers.append((center, token))
    }

    /// Runs `work` on the main actor: at once when already on the main thread (the
    /// workspace and app centers post there), else as soon as the main actor is free.
    private nonisolated static func onMain(_ work: @escaping @MainActor @Sendable () -> Void) {
        if Thread.isMainThread {
            MainActor.assumeIsolated { work() }
        } else {
            Task { @MainActor in work() }
        }
    }
}
