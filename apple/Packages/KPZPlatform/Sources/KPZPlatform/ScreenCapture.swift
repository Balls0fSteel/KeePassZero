// Optional block on screen capture (D12, setting "blockScreenCapture").

#if os(macOS)
    import AppKit

    /// Keeps a window out of screenshots, recordings and screen sharing.
    @MainActor
    public enum ScreenCapture {
        /// Sets whether `window` can be captured. Blocked windows appear blank in captures.
        public static func setBlocked(_ blocked: Bool, for window: NSWindow) {
            window.sharingType = blocked ? .none : .readOnly
        }
    }
#endif
