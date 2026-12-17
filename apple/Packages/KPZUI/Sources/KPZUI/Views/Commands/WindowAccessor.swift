// Finds the NSWindow a SwiftUI view is in (`.background(WindowAccessor { window in ... })`),
// for what SwiftUI has no modifier for: tabbing mode, the tab's lock glyph, the
// screen-capture block (D12).

#if os(macOS)
    import AppKit
    import SwiftUI

    /// An empty view that reports its window each time it moves into one.
    public struct WindowAccessor: NSViewRepresentable {
        let onWindow: @MainActor (NSWindow) -> Void

        public init(_ onWindow: @escaping @MainActor (NSWindow) -> Void) {
            self.onWindow = onWindow
        }

        public func makeNSView(context: Context) -> ReportingView {
            let view = ReportingView()
            view.onWindow = onWindow
            return view
        }

        public func updateNSView(_ view: ReportingView, context: Context) {
            view.onWindow = onWindow
            if let window = view.window { onWindow(window) }
        }

        /// Calls `onWindow` when it is added to a window.
        public final class ReportingView: NSView {
            var onWindow: (@MainActor (NSWindow) -> Void)?

            override public func viewDidMoveToWindow() {
                super.viewDidMoveToWindow()
                if let window { onWindow?(window) }
            }

            // Invisible to VoiceOver and to the keyboard.
            override public func isAccessibilityElement() -> Bool { false }
            override public var acceptsFirstResponder: Bool { false }
        }
    }
#endif
