// Lets a SwiftUI `Table` on the Mac take a much longer list without a stall.
//
// SwiftUI turns on AppKit's automatic row heights. When rows are inserted, AppKit can then
// build the views of every new row to measure it, in sight or not, and throw them away
// again, on the main thread. The time grows faster than the number of rows: about 2 s for
// 540 new entries, 17 s for 1,800. A search that made the list longer froze the app.
//
// Automatic heights are off only while the table takes the new rows. Left off for good,
// the rows trail behind the window when it is resized and the table can end up too wide.

#if os(macOS)
    import AppKit
    import SwiftUI

    extension View {
        /// For a table whose rows all have the standard height of one line. `rows` is what
        /// the table shows; a change of it is seen before the table takes the new rows.
        func quickRowInsertion<Row>(_ rows: [Row]) -> some View {
            background(QuickRowInsertion(rows: rows).accessibilityHidden(true))
        }
    }

    private struct QuickRowInsertion<Row>: NSViewRepresentable {
        let rows: [Row]

        func makeNSView(context: Context) -> TableProbe { TableProbe() }
        func updateNSView(_ view: TableProbe, context: Context) { view.rowsWillChange() }
    }

    /// An empty view behind the table, from which it finds the table.
    private final class TableProbe: NSView {
        private weak var table: NSTableView?
        /// Counts the changes: only the last one turns the automatic heights on again.
        private var change = 0

        func rowsWillChange() {
            guard let window else { return }
            if table?.window !== window { table = nearestTable() }
            guard let table else { return }
            change += 1
            let change = change
            table.usesAutomaticRowHeights = false
            // SwiftUI updates the table at the end of the update this runs in.
            DispatchQueue.main.async { [weak self, weak table] in
                guard self?.change ?? change == change else { return }
                table?.usesAutomaticRowHeights = true
            }
        }

        /// The table in the smallest part of the window that holds one with this view.
        private func nearestTable() -> NSTableView? {
            var branch: NSView = self
            while let parent = branch.superview {
                for view in parent.subviews where view !== branch {
                    if let found = Self.firstTable(in: view) { return found }
                }
                branch = parent
            }
            return nil
        }

        private static func firstTable(in view: NSView) -> NSTableView? {
            if let table = view as? NSTableView { return table }
            for child in view.subviews {
                if let found = firstTable(in: child) { return found }
            }
            return nil
        }

        override func isAccessibilityElement() -> Bool { false }
        override var acceptsFirstResponder: Bool { false }
    }
#endif
