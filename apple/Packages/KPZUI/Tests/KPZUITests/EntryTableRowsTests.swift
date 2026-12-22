// The entry table inside the real database window, off screen. The window is open before
// the database is unlocked, as in the app. A simpler set-up (the table alone in a window)
// does not show the freeze that `quickRowInsertion` prevents.

#if os(macOS)
    import AppKit
    import KPZCore
    import KPZPlatform
    import SwiftUI
    import Testing

    @testable import KPZUI

    @MainActor
    @Suite(.serialized) struct EntryTableRowsTests {
        private static let count = 900

        /// A database with `count` entries; every tenth has "ovh" in its title.
        private func databaseFile() throws -> URL {
            let vault = try Vault.open(
                bytes: Data(contentsOf: fixtureURL(fastFixture)),
                credentials: .password(fastPassword), cancel: nil)
            let root = try vault.info().rootGroupId
            for i in 0..<Self.count {
                let id = try #require(try vault.apply(.addEntry(groupId: root)).createdId)
                let title =
                    switch i {
                    case 0: "ovh two\nlines"
                    case 10: "ovh " + String(repeating: "long ", count: 80)
                    default: i % 10 == 0 ? "ovh \(i)" : "echo \(i)"
                    }
                try vault.apply(
                    .editEntry(
                        entryId: id,
                        changes: [.setField(name: "Title", value: SecretString(title), protect: nil)]))
            }
            let url = FileManager.default.temporaryDirectory
                .appending(path: "kpz-rows-\(UUID()).kdbx")
            try vault.save(options: SaveOptions(allowUpgrade: true), cancel: nil).write(to: url)
            return url
        }

        /// The entry table (the sidebar's outline has one column).
        private func entryTable(in window: NSWindow) -> NSTableView? {
            var queue = [window.contentView].compactMap { $0 }
            while let view = queue.popLast() {
                if let table = view as? NSTableView, table.numberOfColumns >= 4 { return table }
                queue += view.subviews
            }
            return nil
        }

        @Test func aLongerListDoesNotStallTheApp() async throws {
            let url = try databaseFile()
            defer { try? FileManager.default.removeItem(at: url) }
            let t = TestApp()
            let session = t.app.open(url: url)
            let controller = AppController(app: t.app, defaults: t.defaults)
            let window = NSWindow(
                contentRect: NSRect(x: -6000, y: -4000, width: 1080, height: 640),
                styleMask: [.titled, .closable, .resizable, .fullSizeContentView],
                backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            let host = NSHostingController(
                rootView: DatabaseWindow(controller: controller, sessionID: .constant(session.id)))
            host.sceneBridgingOptions = .all
            window.contentViewController = host
            window.setContentSize(NSSize(width: 1080, height: 640))
            window.orderBack(nil)
            defer {
                window.orderOut(nil)
                session.lock()
            }
            try await Task.sleep(for: .milliseconds(200))
            session.unlockForm.password = fastPassword
            await session.unlock()
            let library = try #require(session.library)

            /// Searches, waits until the table shows the result, and returns the longest
            /// time the main actor was held.
            func search(_ text: String, rows: ClosedRange<Int>) async throws -> Duration {
                library.searchText = text
                let clock = ContinuousClock()
                let start = clock.now
                var last = start
                var worst = Duration.zero
                var settled = 0
                while settled < 20, clock.now - start < .seconds(20) {
                    try await Task.sleep(for: .milliseconds(5))
                    worst = max(worst, clock.now - last)
                    last = clock.now
                    settled = rows.contains(entryTable(in: window)?.numberOfRows ?? -1) ? settled + 1 : 0
                }
                #expect(settled == 20, "the table never showed the result of the search")
                return worst
            }

            let all = Self.count...(Self.count + 10)
            _ = try await search("", rows: all)
            let table = try #require(entryTable(in: window))

            for _ in 0..<2 {
                _ = try await search("ovh", rows: 90...90)
                // About 4 s without `quickRowInsertion`, under 0.1 s with it.
                let worst = try await search("", rows: all)
                #expect(worst < .seconds(1), "the main thread was held for \(worst)")
            }

            // Every row, long and two-line titles too, fits the one height.
            _ = try await search("ovh", rows: 90...90)
            var checked = 0
            table.enumerateAvailableRowViews { rowView, row in
                #expect(rowView.frame.height == table.rowHeight + table.intercellSpacing.height)
                for column in 0..<table.numberOfColumns {
                    guard let cell = rowView.view(atColumn: column) as? NSView else { continue }
                    #expect(cell.fittingSize.height <= rowView.frame.height, "row \(row)")
                    checked += 1
                }
            }
            #expect(checked > 20)
        }
    }
#endif
