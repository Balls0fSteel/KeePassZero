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

    /// Counts how often AppKit asks SwiftUI about a row while SwiftUI begins to update the
    /// entry table. SwiftUI already has the new rows then and the table still the old ones:
    /// after a search that made the list shorter, such a question crashed the app.
    @MainActor private enum MidUpdateQuestions {
        static var isUpdating = false
        static var count = 0
        private static var isInstalled = false

        static func install(on table: NSTableView) throws {
            guard !isInstalled else { return }
            isInstalled = true
            let begin = try #require(
                class_getInstanceMethod(NSTableView.self, #selector(NSTableView.beginUpdates)))
            typealias Begin = @convention(c) (NSTableView, Selector) -> Void
            let oldBegin = unsafeBitCast(method_getImplementation(begin), to: Begin.self)
            let newBegin: @convention(block) (NSTableView) -> Void = { table in
                isUpdating = table.style != .sourceList
                oldBegin(table, #selector(NSTableView.beginUpdates))
                isUpdating = false
            }
            method_setImplementation(begin, imp_implementationWithBlock(newBegin))

            let selector = #selector(NSOutlineViewDelegate.outlineView(_:isGroupItem:))
            let owner = try #require((table as? NSOutlineView)?.delegate as? NSObject)
            let ask = try #require(class_getInstanceMethod(type(of: owner), selector))
            typealias Ask = @convention(c) (NSObject, Selector, NSOutlineView, AnyObject) -> Bool
            let oldAsk = unsafeBitCast(method_getImplementation(ask), to: Ask.self)
            let newAsk: @convention(block) (NSObject, NSOutlineView, AnyObject) -> Bool = {
                if isUpdating { count += 1 }
                return oldAsk($0, selector, $1, $2)
            }
            method_setImplementation(ask, imp_implementationWithBlock(newAsk))
        }
    }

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

        /// The entry list or table, not the sidebar.
        private func entryTable(in window: NSWindow) -> NSTableView? {
            var queue = [window.contentView].compactMap { $0 }
            while let view = queue.popLast() {
                if let table = view as? NSTableView, table.style != .sourceList { return table }
                queue += view.subviews
            }
            return nil
        }

        @Test(arguments: [DetailPosition.right, .table])
        func aLongerListDoesNotStallTheApp(position: DetailPosition) async throws {
            let url = try databaseFile()
            defer { try? FileManager.default.removeItem(at: url) }
            let t = TestApp()
            t.app.settings.detailPosition = position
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
            try MidUpdateQuestions.install(on: table)

            for _ in 0..<2 {
                _ = try await search("ovh", rows: 90...90)
                // About 4 s without `quickRowInsertion`, under 0.1 s with it.
                let worst = try await search("", rows: all)
                #expect(worst < .seconds(1), "the main thread was held for \(worst)")
            }

            // Typing at every pace: the next change comes before, during or after the table
            // has taken the last one.
            for pause in [0, 1, 3, 8, 20, 60] {
                for text in ["o", "ov", "ovh", "", "echo", "ovh 1", "e", "zzz", ""] {
                    library.searchText = text
                    try await Task.sleep(for: .milliseconds(pause))
                }
            }
            _ = try await search("", rows: all)
            #expect(MidUpdateQuestions.count == 0)
            #expect((table.numberOfColumns == 1) == (position == .right))
            #expect(table.usesAutomaticRowHeights)

            // Every row, long and two-line titles too, fits the one height.
            _ = try await search("ovh", rows: 90...90)
            let height = position == .right ? EntryTableView.listRowHeight : table.rowHeight
            var checked = 0
            table.enumerateAvailableRowViews { rowView, row in
                #expect(rowView.frame.height == height + table.intercellSpacing.height)
                for column in 0..<table.numberOfColumns {
                    guard let cell = rowView.view(atColumn: column) as? NSView else { continue }
                    #expect(cell.fittingSize.height <= rowView.frame.height, "row \(row)")
                    checked += 1
                }
            }
            #expect(checked > (position == .right ? 8 : 20))
        }
    }
#endif
