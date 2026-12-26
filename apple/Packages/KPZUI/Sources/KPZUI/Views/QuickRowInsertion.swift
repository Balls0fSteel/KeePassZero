// Lets a SwiftUI `Table` on the Mac take a much longer list without a stall.
//
// SwiftUI turns on AppKit's automatic row heights. When rows are inserted, AppKit can then
// build the views of every new row to measure it, in sight or not, and throw them away
// again, on the main thread. The time grows faster than the number of rows: about 2 s for
// 540 new entries, 17 s for 1,800. A search that made the list longer froze the app.
//
// Automatic heights are off only while the table takes the new rows. Left off for good,
// the rows trail behind the window when it is resized and the table can end up too wide.
//
// Switching them makes AppKit forget every height. If it measures again in the middle of
// SwiftUI's update, it asks for the old rows when SwiftUI only has the new ones, and the app
// crashes ("Index out of range") when the list got shorter. So the switch, and the measuring,
// happen just before the list changes, while the table and the list still agree.

#if os(macOS)
    import AppKit
    import SwiftUI

    extension View {
        /// For a table whose rows all have one height: `rowHeight`, or nil for the standard
        /// one of a line. `rows` reads what the table shows from an observable model of the
        /// main actor.
        func quickRowInsertion<Row>(
            rowHeight: CGFloat? = nil, _ rows: @escaping @MainActor () -> [Row]
        ) -> some View {
            background(
                QuickRowInsertion(shown: rows(), rowHeight: rowHeight, rows: rows).accessibilityHidden(true))
        }
    }

    private struct QuickRowInsertion<Row>: NSViewRepresentable {
        /// Makes SwiftUI update this view together with the table.
        let shown: [Row]
        let rowHeight: CGFloat?
        let rows: @MainActor () -> [Row]

        func makeNSView(context: Context) -> TableProbe {
            let probe = TableProbe()
            probe.rowHeight = rowHeight
            return probe
        }
        func updateNSView(_ view: TableProbe, context: Context) {
            view.rowsChanged { _ = rows() }
        }
    }

    /// An empty view behind the table, from which it finds the table.
    private final class TableProbe: NSView {
        var rowHeight: CGFloat?
        private weak var table: NSTableView?
        /// Counts the changes: only the last one turns the automatic heights on again.
        private var change = 0
        private var isWatching = false
        private var read: () -> Void = {}

        /// The list has changed; SwiftUI updates the table at the end of this update.
        func rowsChanged(read: @escaping () -> Void) {
            self.read = read
            watch()
            DispatchQueue.main.async { [weak self, change] in self?.restore(after: change) }
        }

        /// Calls `rowsWillChange` right before the next change of the list.
        private func watch() {
            guard !isWatching else { return }
            isWatching = true
            withObservationTracking(read) { [weak self] in
                MainActor.assumeIsolated { self?.rowsWillChange() }
            }
        }

        private func rowsWillChange() {
            isWatching = false
            change += 1
            // In case SwiftUI finds nothing to update.
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self, change] in
                self?.watch()
                self?.restore(after: change)
            }
            guard let window else { return }
            if table?.window !== window { table = nearestTable() }
            // Already off: an update may be under way, and the heights are known.
            guard let table, table.usesAutomaticRowHeights else { return }
            table.usesAutomaticRowHeights = false
            if let rowHeight { table.rowHeight = rowHeight }
            table.tile()
        }

        private func restore(after change: Int) {
            guard change == self.change, let table, !table.usesAutomaticRowHeights else { return }
            table.usesAutomaticRowHeights = true
            table.tile()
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
