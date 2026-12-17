// The system clipboard on a private named pasteboard: the user's clipboard is never touched.

import Foundation
import Testing

@testable import KPZPlatform

@MainActor
@Test func inMemoryClipboard() {
    let clipboard = InMemoryClipboard()
    clipboard.copy(secret: Data("sentinel".utf8), clearAfter: .seconds(5))
    #expect(clipboard.contents == "sentinel")
    #expect(clipboard.lastClearAfter == .seconds(5))
    clipboard.clearIfOurs()
    #expect(clipboard.contents == nil)
}

#if os(macOS)
    import AppKit

    @MainActor
    private func privatePasteboard() -> NSPasteboard {
        let pasteboard = NSPasteboard(name: NSPasteboard.Name("KPZPlatformTests.\(UUID())"))
        #expect(pasteboard.name != NSPasteboard.general.name)
        return pasteboard
    }

    @MainActor
    @Test func copyWritesStringAndMarkers() {
        let pasteboard = privatePasteboard()
        defer { pasteboard.releaseGlobally() }
        let clipboard = SystemClipboard(pasteboard: pasteboard)
        clipboard.copy(secret: "sentinel-secret", clearAfter: nil)
        #expect(pasteboard.string(forType: .string) == "sentinel-secret")
        let types = pasteboard.types ?? []
        #expect(types.contains(SystemClipboard.concealedType))
        #expect(types.contains(SystemClipboard.transientType))
        #expect(clipboard.ownedChangeCount == pasteboard.changeCount)
        #expect(clipboard.holdsOurCopy)
        clipboard.clearIfOurs()
        #expect(pasteboard.string(forType: .string) == nil)
        #expect(!clipboard.holdsOurCopy)
    }

    @MainActor
    @Test func clearLeavesSomeoneElsesCopy() {
        let pasteboard = privatePasteboard()
        defer { pasteboard.releaseGlobally() }
        let clipboard = SystemClipboard(pasteboard: pasteboard)
        clipboard.copy(secret: "sentinel-secret", clearAfter: nil)
        pasteboard.clearContents()
        pasteboard.setString("user text", forType: .string)
        clipboard.clearIfOurs()
        #expect(pasteboard.string(forType: .string) == "user text")
    }

    /// Our copy is recognised by the change count and a per-copy marker: content another
    /// process wrote is not ours even if the change count we recorded matches it.
    @MainActor
    @Test func ownershipNeedsTheMarker() {
        let pasteboard = privatePasteboard()
        defer { pasteboard.releaseGlobally() }
        let clipboard = SystemClipboard(pasteboard: pasteboard)
        clipboard.copy(secret: "sentinel-secret", clearAfter: nil)
        let marker = pasteboard.data(forType: SystemClipboard.copyMarkerType)
        #expect(marker?.isEmpty == false)
        // A second copy gets a different marker.
        clipboard.copy(secret: "sentinel-secret", clearAfter: nil)
        #expect(pasteboard.data(forType: SystemClipboard.copyMarkerType) != marker)
        #expect(clipboard.holdsOurCopy)

        // The race: foreign content, and a recorded count that happens to match it.
        pasteboard.clearContents()
        pasteboard.setString("user text", forType: .string)
        let raced = SystemClipboard.Ownership(
            changeCount: pasteboard.changeCount, marker: Data("ours".utf8))
        #expect(!SystemClipboard.holds(raced, in: pasteboard))
    }

    @MainActor
    @Test func timedClearOnlyWhenStillOurs() async throws {
        let pasteboard = privatePasteboard()
        defer { pasteboard.releaseGlobally() }
        let clipboard = SystemClipboard(pasteboard: pasteboard)

        clipboard.copy(secret: "sentinel-secret", clearAfter: .milliseconds(50))
        try await Task.sleep(for: .milliseconds(400))
        #expect(pasteboard.string(forType: .string) == nil)

        clipboard.copy(secret: "sentinel-secret", clearAfter: .milliseconds(50))
        pasteboard.clearContents()
        pasteboard.setString("user text", forType: .string)
        try await Task.sleep(for: .milliseconds(400))
        #expect(pasteboard.string(forType: .string) == "user text")

        // A newer copy replaces the pending clear of the older one.
        clipboard.copy(secret: "first", clearAfter: .milliseconds(50))
        clipboard.copy(secret: "second", clearAfter: nil)
        try await Task.sleep(for: .milliseconds(400))
        #expect(pasteboard.string(forType: .string) == "second")
    }
#endif
