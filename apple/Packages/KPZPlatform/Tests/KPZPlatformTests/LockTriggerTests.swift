// Lock triggers with fake notification centers and a fake idle clock.

import Foundation
import Testing

@testable import KPZPlatform

#if os(macOS)
    import AppKit

    @MainActor
    private struct Harness {
        let workspace = NotificationCenter()
        let distributed = NotificationCenter()
        let app = NotificationCenter()
        let idle = Box<TimeInterval>(0)
        let settings = AppSettings(defaults: freshDefaults())
        let triggers: LockTriggers

        init() {
            let idle = self.idle
            triggers = LockTriggers(
                settings: settings,
                centers: .init(workspace: workspace, distributed: distributed, app: app),
                idleSeconds: { idle.value }, pollInterval: .seconds(3600))
        }

        /// The reasons emitted so far: fires a `.quit` marker and collects up to it.
        func drain() async -> [LockReason] {
            triggers.fire(.quit)
            var seen: [LockReason] = []
            for await reason in triggers.reasons {
                seen.append(reason)
                if reason == .quit { break }
            }
            return Array(seen.dropLast())
        }
    }

    @MainActor
    @Test func lockTriggersFire() async {
        let triggers = LockTriggers(centers: .init(
            workspace: NotificationCenter(), distributed: NotificationCenter(),
            app: NotificationCenter()))
        triggers.fire(.quit)
        var iterator = triggers.reasons.makeAsyncIterator()
        #expect(await iterator.next() == .quit)
    }

    @MainActor
    @Test func systemNotificationsBecomeReasons() async {
        let h = Harness()
        h.triggers.start()
        #expect(h.triggers.isRunning)
        h.workspace.post(name: NSWorkspace.willSleepNotification, object: nil)
        h.workspace.post(name: NSWorkspace.screensDidSleepNotification, object: nil)
        h.workspace.post(name: NSWorkspace.sessionDidResignActiveNotification, object: nil)
        h.distributed.post(name: LockTriggers.screenIsLocked, object: nil)
        h.distributed.post(name: LockTriggers.screenSaverDidStart, object: nil)
        // Unrelated notifications are ignored.
        h.workspace.post(name: NSWorkspace.didWakeNotification, object: nil)
        #expect(
            await h.drain() == [.sleep, .screenLocked, .sessionResigned, .screenLocked,
                .screenLocked])

        h.app.post(name: NSApplication.willTerminateNotification, object: nil)
        h.triggers.fire(.idle)
        var iterator = h.triggers.reasons.makeAsyncIterator()
        #expect(await iterator.next() == .quit)
        #expect(await iterator.next() == .idle)
        h.triggers.stop()
    }

    @MainActor
    @Test func switchedOffTriggersStayQuiet() async {
        let h = Harness()
        h.settings.lockOnSleep = false
        h.settings.lockOnScreenLock = false
        h.settings.lockOnUserSwitch = false
        h.triggers.start()
        h.workspace.post(name: NSWorkspace.willSleepNotification, object: nil)
        h.distributed.post(name: LockTriggers.screenIsLocked, object: nil)
        h.workspace.post(name: NSWorkspace.sessionDidResignActiveNotification, object: nil)
        #expect(await h.drain() == [])
        // Switched back on, read at the moment the trigger fires.
        h.settings.lockOnSleep = true
        h.workspace.post(name: NSWorkspace.willSleepNotification, object: nil)
        #expect(await h.drain() == [.sleep])
        h.triggers.stop()
    }

    @MainActor
    @Test func stopRemovesObservers() async {
        let h = Harness()
        h.triggers.start()
        h.triggers.stop()
        #expect(!h.triggers.isRunning)
        h.workspace.post(name: NSWorkspace.willSleepNotification, object: nil)
        #expect(await h.drain() == [])
        // Starting again works.
        h.triggers.start()
        h.workspace.post(name: NSWorkspace.willSleepNotification, object: nil)
        #expect(await h.drain() == [.sleep])
        h.triggers.stop()
    }

    @MainActor
    @Test func idleFiresOncePerIdleStretch() async {
        let h = Harness()
        h.settings.idleLockMinutes = 2
        h.idle.value = 119
        h.triggers.checkIdle()
        #expect(await h.drain() == [])
        h.idle.value = 120
        h.triggers.checkIdle()
        h.idle.value = 500
        h.triggers.checkIdle()
        #expect(await h.drain() == [.idle])
        // Input resumes, then the user goes idle again.
        h.idle.value = 1
        h.triggers.checkIdle()
        h.idle.value = 121
        h.triggers.checkIdle()
        #expect(await h.drain() == [.idle])
        // 0 minutes turns the idle lock off.
        h.settings.idleLockMinutes = 0
        h.idle.value = 1
        h.triggers.checkIdle()
        h.idle.value = 100_000
        h.triggers.checkIdle()
        #expect(await h.drain() == [])
        #expect(!h.triggers.isEnabled(.idle))
    }

    @MainActor
    @Test func idleWithoutSettingsUsesIdleMinutes() async {
        let idle = Box<TimeInterval>(61)
        let triggers = LockTriggers(
            idleMinutes: 1,
            centers: .init(
                workspace: NotificationCenter(), distributed: NotificationCenter(),
                app: NotificationCenter()),
            idleSeconds: { idle.value })
        triggers.checkIdle()
        var iterator = triggers.reasons.makeAsyncIterator()
        #expect(await iterator.next() == .idle)
    }

    @Test func systemIdleSecondsIsPlausible() {
        // Any input event in this session; never negative. (`.null` would read as days.)
        #expect(LockTriggers.systemIdleSeconds() >= 0)
    }
#endif
