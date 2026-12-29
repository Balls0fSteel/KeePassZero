// Small pieces several pages share: the app's icon, a password field with an eye, the message
// after a copy.

import ImageIO
import SwiftUI

#if os(iOS)
    extension Color {
        /// The teal of the app icon (D42). The Mac keeps the accent of the system.
        public static let brand = Color(
            uiColor: UIColor { traits in
                traits.userInterfaceStyle == .dark
                    ? UIColor(red: 0x5C / 255, green: 0xD6 / 255, blue: 0xC8 / 255, alpha: 1)
                    : UIColor(red: 0x05 / 255, green: 0x66 / 255, blue: 0x73 / 255, alpha: 1)
            })
        /// Text on it.
        public static let onBrand = Color(uiColor: .systemBackground)
    }
#endif

/// The app's icon, for the first page and the unlock page.
public struct AppLogo: View {
    let size: CGFloat

    public init(size: CGFloat = 72) { self.size = size }

    private static let image: CGImage? = Bundle.module.url(forResource: "AppLogo", withExtension: "png")
        .flatMap { CGImageSourceCreateWithURL($0 as CFURL, nil) }
        .flatMap { CGImageSourceCreateImageAtIndex($0, 0, nil) }

    public var body: some View {
        if let image = Self.image {
            Image(decorative: image, scale: 1).resizable().interpolation(.high)
                .frame(width: size, height: size)
                .clipShape(.rect(cornerRadius: size * 0.225, style: .continuous))
                .overlay {
                    // The icon is dark at the bottom: an edge on a dark page.
                    RoundedRectangle(cornerRadius: size * 0.225, style: .continuous)
                        .strokeBorder(.white.opacity(0.14), lineWidth: 0.5)
                }
                .accessibilityHidden(true)
        }
    }
}

/// A warning in a form: the symbol is orange, the words stay in a colour that can be read.
public struct WarningLabel: View {
    private let text: Text
    private let symbol: String

    public init(_ text: Text, symbol: String = "exclamationmark.triangle") {
        self.text = text
        self.symbol = symbol
    }

    public var body: some View {
        Label {
            text
        } icon: {
            Image(systemName: symbol).foregroundStyle(.orange).accessibilityHidden(true)
        }
    }
}

extension Image {
    /// A symbol that is a button: large enough for a finger on a phone.
    func tapTarget() -> some View {
        #if os(iOS)
            frame(width: 44, height: 44).contentShape(Rectangle())
        #else
            self
        #endif
    }
}

/// The eye beside a password field.
struct RevealButton: View {
    @Binding var isShown: Bool

    var body: some View {
        Button {
            isShown.toggle()
        } label: {
            Image(systemName: isShown ? "eye.slash" : "eye")
                .tapTarget()
        }
        .buttonStyle(.borderless)
        .accessibilityLabel(Text(isShown ? L("Hide Password") : L("Show Password")))
        .help(Text(isShown ? L("Hide") : L("Show")))
    }
}

/// A password field, or its text while the eye is on.
struct PasswordInput: View {
    let title: LocalizedStringResource
    @Binding var text: String
    let isShown: Bool

    var body: some View {
        if isShown {
            TextField(text: $text) { Text(title) }
                .font(.system(.body, design: .monospaced))
                .autocorrectionDisabled()
                #if os(iOS)
                    .textInputAutocapitalization(.never)
                #endif
        } else {
            SecureField(text: $text) { Text(title) }
        }
    }
}

extension View {
    /// Shows `detail`'s last copy over the bottom of a page and says it to VoiceOver.
    public func showsCopies(of detail: EntryDetailModel?) -> some View {
        modifier(CopyMessage(detail: detail))
    }
}

private struct CopyMessage: ViewModifier {
    let detail: EntryDetailModel?

    func body(content: Content) -> some View {
        content
            // What the notice covers can be scrolled out from under it.
            .contentMargins(.bottom, detail?.lastCopy == nil ? nil : 64, for: .scrollContent)
            .overlay(alignment: .bottom) {
                if let notice = detail?.lastCopy {
                    CopyNoticeView(notice: notice)
                        .padding(.bottom, 16)
                        .transition(.opacity)
                }
            }
            .animation(.default, value: detail?.lastCopy)
            .onChange(of: detail?.lastCopy) {
                // VoiceOver users do not see the notice: say it.
                guard let notice = detail?.lastCopy else { return }
                AccessibilityNotification.Announcement(
                    String(localized: "\(notice.label) copied.", bundle: .module)
                ).post()
            }
    }
}
