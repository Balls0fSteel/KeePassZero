// The one-time-code countdown in a real window that stays off screen: it must run for every
// entry shown, not only for the first.

#if os(macOS)
    import AppKit
    import SwiftUI
    import Testing

    @testable import KPZUI

    @MainActor
    @Suite(.serialized) struct OneTimeCodeTimerTests {
        private struct Pane: View {
            let library: LibraryModel
            var body: some View { EntryDetailView(detail: library.detail) }
        }

        /// Whether the shown code follows the clock: moved 7 s on, the seconds left change.
        private func ticks(_ t: TestApp, _ library: LibraryModel) async throws -> Bool {
            let detail = try #require(library.detail)
            let before = try #require(detail.secondsLeft)
            t.clock.advance(days: 7.0 / 86_400)
            let changed = await waitFor(upTo: 250) { detail.secondsLeft != before ? true : nil }
            return changed == true
        }

        private func waitFor(upTo tries: Int, _ value: () -> Bool?) async -> Bool? {
            for _ in 0..<tries {
                if let found = value() { return found }
                try? await Task.sleep(for: .milliseconds(10))
            }
            return value()
        }

        @Test func countdownRunsForEveryEntryShown() async throws {
            let t = TestApp()
            let session = await t.unlocked(otpFixture, password: otpPassword)
            let library = try #require(session.library)
            let codes = library.visibleEntries.filter(\.hasOneTimeCode).map(\.id)
            let window = NSWindow(
                contentRect: NSRect(x: -6000, y: -4000, width: 480, height: 480),
                styleMask: [.titled], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentViewController = NSHostingController(rootView: Pane(library: library))
            window.orderBack(nil)
            defer {
                window.orderOut(nil)
                session.lock()
            }
            var shown = 0
            for id in codes + codes {
                library.select(entry: id)
                guard library.detail?.secondsLeft != nil else { continue }  // counter-based
                shown += 1
                #expect(try await ticks(t, library), "entry \(shown) stands still")
            }
            #expect(shown >= 4)
            // The library reads the detail again after a save.
            session.reloadLibrary()
            let old = library.detail.map(ObjectIdentifier.init)
            _ = await waitFor(upTo: 300) { library.detail.map(ObjectIdentifier.init) != old ? true : nil }
            #expect(try await ticks(t, library), "stands still after a reload")
        }
    }
#endif
