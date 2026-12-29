// The two window layouts (UX.md, Main layout) in a real window that stays off screen:
// switching, the remembered divider and a search field that never leaves its pane.

#if os(macOS)
    import AppKit
    import KPZPlatform
    import SwiftUI
    import Testing

    @testable import KPZUI

    @MainActor
    @Suite(.serialized) struct LayoutTests {
        private static let dividerKey = "NSSplitView Subview Frames KPZDetailBelow"

        private func horizontalSplit(_ window: NSWindow) -> NSSplitView? {
            var queue = window.contentView.map { [$0] } ?? []
            while let view = queue.popLast() {
                if let split = view as? NSSplitView, !split.isVertical { return split }
                queue += view.subviews
            }
            return nil
        }

        private func searchField(_ window: NSWindow) -> NSTextField? {
            var queue = (window.contentView?.superview).map { [$0] } ?? []
            while let view = queue.popLast() {
                if let field = view as? NSTextField, field.isEditable { return field }
                queue += view.subviews
            }
            return nil
        }

        private func picture(_ window: NSWindow, _ name: String) throws {
            guard let frame = window.contentView?.superview,
                let rep = frame.bitmapImageRepForCachingDisplay(in: frame.bounds)
            else { return }
            frame.cacheDisplay(in: frame.bounds, to: rep)
            if let image = rep.cgImage { try Snapshot.writePNG(image, name: name) }
        }

        @Test func switchingLayoutsKeepsTheSelectionAndTheSearchFieldInItsPane() async throws {
            let saved = UserDefaults.standard.object(forKey: Self.dividerKey)
            UserDefaults.standard.removeObject(forKey: Self.dividerKey)
            defer { UserDefaults.standard.set(saved, forKey: Self.dividerKey) }
            let t = TestApp()
            let (session, url) = try await openCopy(t)
            defer { removeCopy(url) }
            let library = try #require(session.library)
            library.select(entry: library.visibleEntries.first?.id)
            let selected = try #require(library.selectedEntryID)
            let controller = AppController(app: t.app, defaults: t.defaults)
            func open() -> NSWindow {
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
                return window
            }
            let window = open()
            defer { window.orderOut(nil) }
            _ = await waitFor { searchField(window) }

            for position in [DetailPosition.right, .below, .table, .right, .below] {
                t.app.settings.detailPosition = position
                let switched = await waitFor {
                    (horizontalSplit(window) != nil) == (position == .below) && searchField(window) != nil
                        ? true : nil
                }
                #expect(switched == true)
                #expect(library.selectedEntryID == selected)
                for width: CGFloat in [820, 900, 1080, 1500] {
                    window.setContentSize(NSSize(width: width, height: 640))
                    window.layoutIfNeeded()
                    try await Task.sleep(for: .milliseconds(60))
                    let field = try #require(searchField(window))
                    // Below the title bar, not in the toolbar that crosses the dividers.
                    let inWindow = field.convert(field.bounds, to: nil)
                    #expect(inWindow.maxY <= window.contentLayoutRect.maxY)
                    // Inside one pane of every vertical split view around it.
                    var view: NSView = field
                    while let parent = view.superview {
                        if let split = parent as? NSSplitView, split.isVertical {
                            let pane = view.convert(view.bounds, to: nil)
                            #expect(inWindow.minX >= pane.minX && inWindow.maxX <= pane.maxX)
                        }
                        view = parent
                    }
                    if width == 1080 || width == 820 {
                        try picture(window, "Window-\(position.rawValue)-\(Int(width))")
                    }
                }
            }

            // The divider goes where it is put and a new window opens with it there.
            window.setContentSize(NSSize(width: 1080, height: 640))
            let split = try #require(horizontalSplit(window))
            let named = await waitFor { split.autosaveName != nil ? true : nil }
            #expect(named == true)
            split.setPosition(200, ofDividerAt: 0)
            try await Task.sleep(for: .milliseconds(100))
            let height = try #require(split.arrangedSubviews.first?.frame.height)
            #expect(abs(height - 200) < 3)
            let second = open()
            defer { second.orderOut(nil) }
            let again = await waitFor { horizontalSplit(second)?.autosaveName != nil ? horizontalSplit(second) : nil }
            try await Task.sleep(for: .milliseconds(100))
            let restored = try #require(again?.arrangedSubviews.first?.frame.height)
            #expect(abs(restored - height) < 3)
            session.lock()
        }

        /// A banner above the entries once made the split view higher than the window, whose
        /// contents then slid out of sight.
        @Test func aBannerLeavesTheSplitViewInsideTheWindow() async throws {
            let t = TestApp()
            let (session, url) = try await openCopy(t)
            defer { removeCopy(url) }
            let editor = try #require(session.editor)
            let controller = AppController(app: t.app, defaults: t.defaults)
            try FileManager.default.removeItem(at: url)
            let root = try #require(try editor.vault.groups().first).id
            try editor.apply(.addGroup(parentId: root, name: "Unsaved"))
            #expect(!(await editor.save()))
            #expect(editor.lastFailure == .fileMissing)
            for position in [DetailPosition.right, .table, .below] {
                t.app.settings.detailPosition = position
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
                defer { window.orderOut(nil) }
                _ = await waitFor { searchField(window) }
                try await Task.sleep(for: .milliseconds(200))
                window.layoutIfNeeded()
                let height = try #require(window.contentView).frame.height
                var queue = window.contentView.map { [$0] } ?? []
                var splits = 0
                while let view = queue.popLast() {
                    if view is NSSplitView {
                        splits += 1
                        #expect(view.frame.height <= height + 1, "\(position)")
                    }
                    queue += view.subviews
                }
                #expect(splits > 0)
                try picture(window, "Window-banner-\(position.rawValue)")
            }
            session.lock()
        }
    }
#endif
